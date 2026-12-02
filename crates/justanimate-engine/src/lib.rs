//! 生图后端适配器。目前只有 ComfyUI（本地 HTTP）。
//!
//! 对应 `scripts/gen.py`：同一个节点图、同一套风格词。
//! 模型是 Z-Image-Turbo（Apache-2.0，8 步、CFG 1），配像素风 LoRA。

use std::time::Duration;

use serde_json::{Value, json};

/// 单物件、纯色底、少细节——后处理才能切得干净、缩得清楚。
pub const STYLE: &str = "pixel art game sprite, {subject}, one single object, isolated, \
full object in frame, simple flat shapes, minimal detail, thick dark outline, \
plain solid white background, post-apocalyptic wasteland, muted palette";

/// Z-Image-Turbo 的文件名（Comfy-Org 打包版）。
const UNET: &str = "z_image_turbo_bf16.safetensors";
const CLIP: &str = "qwen_3_4b.safetensors";
const VAE: &str = "ae.safetensors";
/// 像素风 LoRA；触发词是 "Pixel art style."，风格词里已经有 pixel art
const LORA: &str = "pixel_art_style_z_image_turbo.safetensors";

/// 采样步数。turbo 模型 8 步就够，再多是浪费。
const STEPS: u32 = 8;

/// Z-Image 的节点图。
///
/// CFG 是 1，负向分支实际不参与计算，所以负面提示词写什么都没用——
/// 压掉网格/多物件只能靠正面描述写清楚。negative 按官方 workflow 用 ZeroOut 占位。
pub fn workflow(prompt: &str, seed: u64, size: u32, count: u32) -> Value {
    json!({
        "11": { "class_type": "UNETLoader", "inputs": { "unet_name": UNET, "weight_dtype": "default" } },
        "12": {
            "class_type": "CLIPLoader",
            "inputs": { "clip_name": CLIP, "type": "lumina2", "device": "default" }
        },
        "13": { "class_type": "VAELoader", "inputs": { "vae_name": VAE } },
        "14": {
            "class_type": "ModelSamplingAuraFlow",
            "inputs": { "model": ["11", 0], "shift": 3.0 }
        },
        "15": {
            "class_type": "LoraLoaderModelOnly",
            "inputs": { "model": ["14", 0], "lora_name": LORA, "strength_model": 1.0 }
        },
        "6": {
            "class_type": "TextEncodeZImageOmni",
            "inputs": { "clip": ["12", 0], "prompt": prompt, "auto_resize_images": true }
        },
        "7": { "class_type": "ConditioningZeroOut", "inputs": { "conditioning": ["6", 0] } },
        "5": {
            "class_type": "EmptySD3LatentImage",
            "inputs": { "width": size, "height": size, "batch_size": count }
        },
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "model": ["15", 0],
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0],
                "seed": seed,
                "steps": STEPS,
                "cfg": 1.0,
                "sampler_name": "res_multistep",
                "scheduler": "simple",
                "denoise": 1.0
            }
        },
        "8": { "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["13", 0] } },
        "9": {
            "class_type": "SaveImage",
            "inputs": { "images": ["8", 0], "filename_prefix": "justanimate" }
        }
    })
}

pub struct ComfyClient {
    base: String,
    /// 轮询 /history 的总时长上限
    timeout: Duration,
}

impl ComfyClient {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            // Z-Image 出 1024² 单张约 5 分钟，4 张一批要留足
            timeout: Duration::from_secs(60 * 30),
        }
    }

    /// 出 `count` 张图，返回每张的 PNG 字节。
    pub fn generate(&self, subject: &str, seed: u64, size: u32, count: u32) -> Result<Vec<Vec<u8>>, String> {
        let prompt = STYLE.replace("{subject}", subject);
        let body = json!({ "prompt": workflow(&prompt, seed, size, count) });

        let reply: Value = ureq::post(&format!("{}/prompt", self.base))
            .send_json(body)
            .map_err(|e| format!("提交任务失败：{e}"))?
            .into_json()
            .map_err(|e| format!("解析 /prompt 响应失败：{e}"))?;
        let id = reply["prompt_id"]
            .as_str()
            .ok_or("ComfyUI 没有返回 prompt_id")?
            .to_string();

        let deadline = std::time::Instant::now() + self.timeout;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(500));
            let history: Value = ureq::get(&format!("{}/history/{id}", self.base))
                .call()
                .map_err(|e| format!("查询任务失败：{e}"))?
                .into_json()
                .map_err(|e| format!("解析 /history 响应失败：{e}"))?;
            if let Some(entry) = history.get(&id) {
                return self.download(entry);
            }
        }
        Err("等待 ComfyUI 超时".to_string())
    }

    fn download(&self, entry: &Value) -> Result<Vec<Vec<u8>>, String> {
        let mut out = Vec::new();
        for node in entry["outputs"].as_object().into_iter().flat_map(|o| o.values()) {
            for image in node["images"].as_array().into_iter().flatten() {
                let filename = image["filename"].as_str().unwrap_or_default();
                let subfolder = image["subfolder"].as_str().unwrap_or_default();
                let kind = image["type"].as_str().unwrap_or("output");
                let url = format!(
                    "{}/view?filename={}&subfolder={}&type={}",
                    self.base, filename, subfolder, kind
                );
                let mut bytes = Vec::new();
                ureq::get(&url)
                    .call()
                    .map_err(|e| format!("下载 {filename} 失败：{e}"))?
                    .into_reader()
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("读取 {filename} 失败：{e}"))?;
                out.push(bytes);
            }
        }
        if out.is_empty() {
            return Err("ComfyUI 没有返回图片".to_string());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_substitutes_prompt_and_sizes() {
        let w = workflow("pixel art, a can", 7, 1024, 4);
        assert_eq!(w["6"]["inputs"]["prompt"], "pixel art, a can");
        assert_eq!(w["5"]["inputs"]["width"], 1024);
        assert_eq!(w["5"]["inputs"]["batch_size"], 4);
        assert_eq!(w["3"]["inputs"]["seed"], 7);
        // 提示词要真的进到采样器的正向输入里，而不是只挂在节点上
        assert_eq!(w["3"]["inputs"]["positive"][0], "6");
        // 像素 LoRA 要接在模型链上
        assert_eq!(w["3"]["inputs"]["model"][0], "15");
        assert_eq!(w["15"]["inputs"]["model"][0], "14");
    }

    #[test]
    fn turbo_settings_are_not_sdxl_leftovers() {
        let w = workflow("x", 1, 1024, 1);
        assert_eq!(w["3"]["inputs"]["steps"], 8, "turbo 只跑 8 步");
        assert_eq!(w["3"]["inputs"]["cfg"], 1.0, "CFG 1，负向分支不参与");
        assert_eq!(w["12"]["inputs"]["type"], "lumina2", "Z-Image 用 lumina2 的文本编码器");
        assert_eq!(w["11"]["inputs"]["unet_name"], "z_image_turbo_bf16.safetensors");
    }

    #[test]
    fn style_keeps_the_subject_and_the_single_object_wording() {
        let prompt = STYLE.replace("{subject}", "a rusty water can");
        assert!(prompt.contains("a rusty water can"));
        assert!(prompt.contains("one single object"));
        assert!(!prompt.contains("{subject}"));
    }
}
