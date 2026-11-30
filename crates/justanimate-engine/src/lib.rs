//! 生图后端适配器。目前只有 ComfyUI（本地 HTTP）。
//!
//! 对应 `scripts/gen.py`：同一个节点图、同一套风格词。

use std::time::Duration;

use serde_json::{Value, json};

/// 单物件、纯色底、少细节——后处理才能切得干净、缩得清楚。
pub const STYLE: &str = "pixel art game sprite, {subject}, one single object, isolated, \
full object in frame, simple flat shapes, minimal detail, thick dark outline, \
plain solid white background, post-apocalyptic wasteland, muted palette";

pub const NEGATIVE: &str = "blurry, smooth gradient, photo, 3d render, antialiasing, low contrast, \
multiple objects, grid, sprite sheet, character sheet, collection, set, \
text, watermark, scenery, background detail, shadow";

const CKPT: &str = "sd_xl_base_1.0.safetensors";
const LORA: &str = "pixel-art-xl.safetensors";

/// SDXL 的节点图。文本里已经含提示词，节点 id 与 ComfyUI 导出的习惯一致。
pub fn workflow(prompt: &str, negative: &str, seed: u64, size: u32, count: u32) -> Value {
    json!({
        "4": { "class_type": "CheckpointLoaderSimple", "inputs": { "ckpt_name": CKPT } },
        "10": {
            "class_type": "LoraLoader",
            "inputs": {
                "model": ["4", 0],
                "clip": ["4", 1],
                "lora_name": LORA,
                "strength_model": 1.0,
                "strength_clip": 1.0
            }
        },
        "6": { "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": ["10", 1] } },
        "7": { "class_type": "CLIPTextEncode", "inputs": { "text": negative, "clip": ["10", 1] } },
        "5": {
            "class_type": "EmptyLatentImage",
            "inputs": { "width": size, "height": size, "batch_size": count }
        },
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "model": ["10", 0],
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0],
                "seed": seed,
                "steps": 25,
                "cfg": 7.0,
                "sampler_name": "dpmpp_2m",
                "scheduler": "karras",
                "denoise": 1.0
            }
        },
        "8": { "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["4", 2] } },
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
            timeout: Duration::from_secs(300),
        }
    }

    /// 出 `count` 张图，返回每张的 PNG 字节。
    pub fn generate(&self, subject: &str, seed: u64, size: u32, count: u32) -> Result<Vec<Vec<u8>>, String> {
        let prompt = STYLE.replace("{subject}", subject);
        let body = json!({ "prompt": workflow(&prompt, NEGATIVE, seed, size, count) });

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
        let w = workflow("pixel art, a can", NEGATIVE, 7, 512, 4);
        assert_eq!(w["6"]["inputs"]["text"], "pixel art, a can");
        assert_eq!(w["5"]["inputs"]["width"], 512);
        assert_eq!(w["5"]["inputs"]["batch_size"], 4);
        assert_eq!(w["3"]["inputs"]["seed"], 7);
        // 提示词要真的进到采样器的正向输入里，而不是只挂在节点上
        assert_eq!(w["3"]["inputs"]["positive"][0], "6");
        assert_eq!(w["3"]["inputs"]["model"][0], "10");
    }

    #[test]
    fn style_keeps_the_subject_and_the_single_object_wording() {
        let prompt = STYLE.replace("{subject}", "a rusty water can");
        assert!(prompt.contains("a rusty water can"));
        assert!(prompt.contains("one single object"));
        assert!(!prompt.contains("{subject}"));
    }
}
