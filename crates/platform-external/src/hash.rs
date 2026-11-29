//! manifest 的规范化 JSON 与内容哈希（契约 §9.11）。
//!
//! `contentHash` 必须对"键顺序不同但语义相同"的 manifest 稳定：
//! 递归按键排序后序列化，再取 SHA-256。

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::manifest::ExternalManifest;

/// 规范化 JSON：对象键排序、紧凑输出；数组保持原顺序。
pub fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("string key serializes"));
                out.push(':');
                out.push_str(&canonical_json(&map[*key]));
            }
            out.push('}');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).expect("scalar serializes"),
    }
}

/// 计算 manifest 的内容哈希（小写 hex）。
pub fn manifest_hash(manifest: &ExternalManifest) -> Result<String, serde_json::Error> {
    let value = serde_json::to_value(manifest)?;
    let canonical = canonical_json(&value);
    let digest = Sha256::digest(canonical.as_bytes());
    Ok(hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> ExternalManifest {
        serde_json::from_value(json!({
            "id": "demo",
            "name": "Demo",
            "version": "1.0.0",
            "capabilities": ["manifest", "config"],
            "permissions": [],
            "menus": [],
            "runtime": {
                "kind": "remote",
                "baseUrl": "https://demo.example.com",
                "contract": "1.0",
                "reachability": "bidirectional"
            }
        }))
        .unwrap()
    }

    #[test]
    fn object_key_order_does_not_matter() {
        let left = json!({"b": 1, "a": {"d": 2, "c": 3}});
        let right = json!({"a": {"c": 3, "d": 2}, "b": 1});
        assert_eq!(canonical_json(&left), canonical_json(&right));
    }

    #[test]
    fn array_order_matters() {
        assert_ne!(
            canonical_json(&json!([1, 2])),
            canonical_json(&json!([2, 1]))
        );
    }

    #[test]
    fn manifest_hash_is_stable() {
        let manifest = manifest();
        assert_eq!(
            manifest_hash(&manifest).unwrap(),
            manifest_hash(&manifest).unwrap()
        );
        assert_eq!(manifest_hash(&manifest).unwrap().len(), 64);
    }
}
