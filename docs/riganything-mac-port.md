# RigAnything 在 Apple Silicon 上跑起来

上游：https://github.com/Isabella98Liu/RigAnything（Adobe Research License，仅限非商业研究）

在 macOS 26 / Apple Silicon + torch 2.15 (MPS) 上实测通过，两个示例模型都出了骨架和蒙皮。
改了 6 处，都是把写死的 CUDA 换成设备无关写法：

```diff
@@ -66,9 +66,10 @@
     # Then assign the mesh skinning weights to the glb vertex
     # This is a naive implementation, can be optimized
     glb_skinning = []
-    glb_vert = torch.from_numpy(glb_vert)
-    mesh_vert = torch.from_numpy(mesh_vert).to(device)
-    mesh_skinning = torch.from_numpy(mesh_skinning).to(device)
+    # mac 移植：numpy 默认 float64，MPS 不支持，统一转 float32
+    glb_vert = torch.from_numpy(glb_vert).float()
+    mesh_vert = torch.from_numpy(mesh_vert).float().to(device)
+    mesh_skinning = torch.from_numpy(mesh_skinning).float().to(device)
 
     from tqdm import tqdm
 
@@ -86,8 +87,14 @@
     return glb_skinning
 
 
-device = "cuda:0"  # Use first GPU
-torch.cuda.set_device(device)
+# --- mac 移植：按可用设备挑 ---
+if torch.cuda.is_available():
+    device = "cuda:0"
+    torch.cuda.set_device(device)
+elif getattr(torch.backends, "mps", None) is not None and torch.backends.mps.is_available():
+    device = "mps"
+else:
+    device = "cpu"
 torch.manual_seed(777)  # Single consistent seed
 print(f"Using device {device}")
 ddp_rank = 0
@@ -177,8 +184,10 @@
 ##############################################################################################################
 # tf32 setup
 ##############################################################################################################
-torch.backends.cuda.matmul.allow_tf32 = config.training.use_tf32
-torch.backends.cudnn.allow_tf32 = config.training.use_tf32
+if torch.cuda.is_available():
+    torch.backends.cuda.matmul.allow_tf32 = config.training.use_tf32
+if torch.cuda.is_available():
+    torch.backends.cudnn.allow_tf32 = config.training.use_tf32
 
 ##############################################################################################################
 # Overview job
@@ -259,7 +268,7 @@
 # AMP setup
 ##############################################################################################################
 enable_grad_scaler = config.training.use_amp and config.training.amp_dtype == "fp16"
-scaler = torch.cuda.amp.GradScaler(enabled=enable_grad_scaler)
+scaler = torch.cuda.amp.GradScaler(enabled=enable_grad_scaler) if device.startswith("cuda") else None
 amp_dtype_mapping = {
     "fp16": torch.float16,
     "bf16": torch.bfloat16,
@@ -278,8 +287,8 @@
 
     model.eval()
     with torch.no_grad(), torch.autocast(
-        enabled=config.training.use_amp,
-        device_type="cuda",
+        enabled=config.training.use_amp and device.startswith("cuda"),
+        device_type="cuda" if device.startswith("cuda") else ("mps" if device == "mps" else "cpu"),
         dtype=amp_dtype_mapping[config.training.amp_dtype],
     ):
         item_list = [args.mesh_path]
@@ -451,5 +460,6 @@
             model.save_results(
                 batch_dir, result, batch, save_all=True, steps=idx, save_skeleton=True
             )
-        torch.cuda.empty_cache()
+        if device.startswith("cuda"):
+            torch.cuda.empty_cache()
     exit(0)
@@ -68,7 +68,7 @@
         attn_fc_bias=False,
         attn_fc_dropout=0.0,
         use_flashatt_v2=False,
-        device="cuda",
+        device=None,
     ):
         super(CustomCausalAttention, self).__init__()
         assert (
@@ -105,7 +105,11 @@
         tri_mask = torch.masked_fill(tri_mask, tri_mask == 0.0, float("-inf"))
         tri_mask = torch.masked_fill(tri_mask, tri_mask == 1.0, 0)
         self.attention_mask_flash[n_pc:, n_pc:] = tri_mask
-        self.attention_mask = ~self.attention_mask_flash.to(torch.bool).to(device)
+        # mac 移植：不写死设备，mask 在 forward 里按输入张量搬
+        mask = self.attention_mask_flash.to(torch.bool)
+        if device is not None:
+            mask = mask.to(device)
+        self.attention_mask = ~mask
 
         # kv cache
         self.max_batch_size = 1
@@ -146,7 +150,7 @@
             assert x.shape[-2] == (
                 self.n_pc + self.n_joints
             ), f"Input tensor shape {x.shape} does not match the expected shape"
-            attn_mask = self.attention_mask
+            attn_mask = self.attention_mask.to(x.device)
         else:
             attn_mask = attn_mask.to(torch.bool).to(x.device)
 
@@ -179,10 +183,9 @@
                 raise NotImplementedError("Subset attention is not supported yet")
             else:
                 # Use the cached kv
-                k_to_use = self.k_cache[:batch_size, :, :end_pos, :].to(
-                    torch.float16
-                )  # bnld
-                v_to_use = self.v_cache[:batch_size, :, :end_pos, :].to(torch.float16)
+                # mac 移植：跟随 query 的 dtype，否则 MPS 上 fp32/fp16 混用会报错
+                k_to_use = self.k_cache[:batch_size, :, :end_pos, :].to(q.dtype)  # bnld
+                v_to_use = self.v_cache[:batch_size, :, :end_pos, :].to(q.dtype)
 
                 if attn_mask is not None:
                     cache_attn_mask = attn_mask[:, : start_pos + seq_len]
@@ -61,12 +61,12 @@
     def sample(self, z, temperature=1.0, cfg=1.0):
         # diffusion loss sampling
         if not cfg == 1.0:
-            noise = torch.randn(z.shape[0] // 2, self.in_channels).cuda()
+            noise = torch.randn(z.shape[0] // 2, self.in_channels, device=z.device, dtype=z.dtype)
             noise = torch.cat([noise, noise], dim=0)
             model_kwargs = dict(c=z, cfg_scale=cfg)
             sample_fn = self.net.forward_with_cfg
         else:
-            noise = torch.randn(z.shape[0], self.in_channels).cuda()
+            noise = torch.randn(z.shape[0], self.in_channels, device=z.device, dtype=z.dtype)
             model_kwargs = dict(c=z)
             sample_fn = self.net.forward
 
@@ -515,7 +515,7 @@
         if noise is not None:
             img = noise
         else:
-            img = th.randn(*shape).cuda()
+            img = th.randn(*shape, device=next(model.parameters()).device)
         indices = list(range(self.num_timesteps))[::-1]
 
         if progress:
@@ -525,7 +525,7 @@
             indices = tqdm(indices)
 
         for i in indices:
-            t = th.tensor([i] * shape[0]).cuda()
+            t = th.tensor([i] * shape[0], device=img.device)
             with th.no_grad():
                 out = self.p_sample(
                     model,
@@ -685,7 +685,7 @@
         if noise is not None:
             img = noise
         else:
-            img = th.randn(*shape).cuda()
+            img = th.randn(*shape, device=next(model.parameters()).device)
         indices = list(range(self.num_timesteps))[::-1]
 
         if progress:
@@ -695,7 +695,7 @@
             indices = tqdm(indices)
 
         for i in indices:
-            t = th.tensor([i] * shape[0]).cuda()
+            t = th.tensor([i] * shape[0], device=img.device)
             with th.no_grad():
                 out = self.ddim_sample(
                     model,
@@ -898,7 +898,7 @@
                             dimension equal to the length of timesteps.
     :return: a tensor of shape [batch_size, 1, ...] where the shape has K dims.
     """
-    res = th.from_numpy(arr).to(device=timesteps.device)[timesteps].float()
+    res = th.from_numpy(arr).float().to(device=timesteps.device)[timesteps]
     while len(res.shape) < len(broadcast_shape):
         res = res[..., None]
     return res + th.zeros(broadcast_shape, device=timesteps.device)
```

## 环境

```bash
uv venv --python 3.11 .venv
uv pip install --python .venv/bin/python torch torchvision
uv pip install --python .venv/bin/python -r requirements.txt easydict omegaconf
curl -L -C - -o ckpt/riganything_ckpt.pt https://hf-mirror.com/Isabellaliu/RigAnything/resolve/main/riganything_ckpt.pt
```

跑的时候带上 `PYTORCH_ENABLE_MPS_FALLBACK=1`。
