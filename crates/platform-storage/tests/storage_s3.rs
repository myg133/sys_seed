//! **S3 传输层的真实端点测试**（TD-059 的判据）。
//!
//! # 为什么是 env-gated
//!
//! 这些用例要打**真实 S3 端点**（本地 MinIO 或真 AWS）。没有端点时跳过 ——
//! 报 `skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT`，**不是**假装通过。
//!
//! # 跑法
//!
//! ```bash
//! # 起 MinIO（见 deploy/README 或本地 podman）
//! BASE_STORAGE_S3_TEST_ENDPOINT=127.0.0.1:9000 \
//! BASE_STORAGE_S3_TEST_ACCESS_KEY=baseminio \
//! BASE_STORAGE_S3_TEST_SECRET_KEY=baseminio12345 \
//! BASE_STORAGE_S3_TEST_BUCKET=base-storage-test \
//! cargo test -p platform-storage --test storage_s3 -- --nocapture
//! ```
//!
//! # ⚠️ 跑之前要明白的两件事
//!
//! 1. 用例会在桶里**创建并删除**自己的对象（key 带随机后缀，不碰别人的对象）；
//! 2. 桶不存在时用例会**自动创建**（`ensure_bucket`）—— 这对 MinIO 无副作用。

use bytes::Bytes;
use platform_storage::object_store::ObjectStore;
use platform_storage::object_store::s3::{S3Config, S3Store, is_transport_wired};
use platform_storage::{ServiceError, StorageError};

/// 从环境变量读一个 S3 端点配置；缺任何一个 → `None`（跳过）。
fn test_config() -> Option<S3Config> {
    let endpoint = std::env::var("BASE_STORAGE_S3_TEST_ENDPOINT").ok()?;
    let access_key = std::env::var("BASE_STORAGE_S3_TEST_ACCESS_KEY").ok()?;
    let secret_key = std::env::var("BASE_STORAGE_S3_TEST_SECRET_KEY").ok()?;
    let bucket = std::env::var("BASE_STORAGE_S3_TEST_BUCKET")
        .unwrap_or_else(|_| "base-storage-test".to_string());
    let region =
        std::env::var("BASE_STORAGE_S3_TEST_REGION").unwrap_or_else(|_| "us-east-1".to_string());
    let use_tls = endpoint.starts_with("https://") || endpoint.ends_with(":443");
    // 允许端点写成 `http://127.0.0.1:9000`（去掉协议前缀）。
    let endpoint = endpoint
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    Some(S3Config::new(
        region, endpoint, bucket, access_key, secret_key, use_tls,
    ))
}

fn init_logs() {
    // 失败时要能看到 s3 端点的状态码与响应体（截断 512 字节）。
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_test_writer()
        .try_init();
}

fn store_or_skip() -> Option<S3Store> {
    init_logs();
    let config = test_config()?;
    let store = S3Store::new(config);
    Some(store)
}

fn unique_key(tag: &str, name: &str) -> String {
    format!("tests/{tag}/{}-{name}", uuid::Uuid::new_v4().simple())
}

#[tokio::test]
async fn the_transport_is_wired() {
    assert!(is_transport_wired());
}

/// 主路径：ensure_bucket → put → get → delete（幂等）。
#[tokio::test]
async fn put_get_delete_roundtrip_against_a_real_endpoint() {
    let Some(store) = store_or_skip() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT（见本文件的文档）");
        return;
    };
    store.ensure_bucket().await.expect("ensure_bucket");
    // 二次 ensure 幂等（桶已存在只发 HEAD）。
    store.ensure_bucket().await.expect("ensure_bucket 幂等");

    let key = unique_key("roundtrip", "a.bin");
    let payload = Bytes::from(vec![7u8; 4096]);
    store.put(&key, payload.clone()).await.expect("put");
    let got = store.get(&key).await.expect("get");
    assert_eq!(got, payload, "读回必须逐字节相同");

    // 覆盖写。
    let replaced = Bytes::from_static(b"replaced");
    store.put(&key, replaced.clone()).await.expect("put 覆盖");
    assert_eq!(store.get(&key).await.expect("get 覆盖"), replaced);

    store.delete(&key).await.expect("delete");
    // 幂等：再删一次也成功。
    store.delete(&key).await.expect("delete 幂等");
    // 已删除 → OBJECT_NOT_FOUND。
    let error = store.get(&key).await.expect_err("删除后取不到");
    assert_eq!(error.code(), "STORAGE_OBJECT_NOT_FOUND", "{error:?}");
}

/// 中文与空格 key 也能走通（path 编码的判据）。
#[tokio::test]
async fn non_ascii_keys_roundtrip() {
    let Some(store) = store_or_skip() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT");
        return;
    };
    store.ensure_bucket().await.expect("ensure_bucket");
    let key = unique_key("encoding", "含中文 与空格.txt");
    store
        .put(&key, Bytes::from_static(b"ok"))
        .await
        .expect("put 中文 key");
    assert_eq!(store.get(&key).await.expect("get 中文 key"), "ok");
    store.delete(&key).await.expect("delete");
}

/// 分片全流程：create → upload 3 片 → list_parts 升序 → complete → sha256。
#[tokio::test]
async fn multipart_roundtrip_and_checksum() {
    let Some(store) = store_or_skip() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT");
        return;
    };
    store.ensure_bucket().await.expect("ensure_bucket");

    let key = unique_key("multipart", "big.bin");
    let upload_id = uuid::Uuid::new_v4().to_string();
    store
        .create_multipart(&upload_id, &key, 3)
        .await
        .expect("create_multipart");

    // ⚠️ S3 协议：**除最后一片外每片 ≥ 5 MiB**（EntityTooSmall）。
    // 平台的默认 `storage.partSizeBytes` 是 8 MiB，满足该约束。
    const FIVE_MIB: usize = 5 * 1024 * 1024;
    // 故意乱序上传（2 → 1 → 3）—— complete 必须按片号升序合并。
    let parts = [
        (2u32, Bytes::from(vec![2u8; FIVE_MIB])),
        (1u32, Bytes::from(vec![1u8; FIVE_MIB])),
        (3u32, Bytes::from(vec![3u8; 512])),
    ];
    for (number, bytes) in parts {
        store
            .upload_part(&upload_id, number, bytes)
            .await
            .expect("upload_part");
    }

    let listed = store.list_parts(&upload_id).await.expect("list_parts");
    assert_eq!(listed, vec![1, 2, 3], "list_parts 必须升序");

    let digest = store
        .complete_multipart(&upload_id, &key, 3)
        .await
        .expect("complete_multipart");

    // 期望内容 = 1 片 + 2 片 + 3 片（按片号）。
    let mut expected = Vec::new();
    expected.extend_from_slice(&[1u8; FIVE_MIB]);
    expected.extend_from_slice(&[2u8; FIVE_MIB]);
    expected.extend_from_slice(&[3u8; 512]);
    let expected_digest = {
        use sha2::Digest as _;
        let mut out = String::new();
        for byte in sha2::Sha256::digest(&expected) {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    };
    assert_eq!(
        digest, expected_digest,
        "complete 返回的 sha256 必须是合并后内容的摘要"
    );

    let got = store.get(&key).await.expect("get 合并对象");
    assert_eq!(got.to_vec(), expected, "合并后内容必须按片号升序");

    // 清理。
    store.delete(&key).await.expect("delete");
}

/// 缺片 → `PART_MISSING`（且缺的片号要准确）。
#[tokio::test]
async fn complete_reports_the_missing_parts() {
    let Some(store) = store_or_skip() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT");
        return;
    };
    store.ensure_bucket().await.expect("ensure_bucket");

    let key = unique_key("missing", "partial.bin");
    let upload_id = uuid::Uuid::new_v4().to_string();
    store
        .create_multipart(&upload_id, &key, 3)
        .await
        .expect("create_multipart");
    store
        .upload_part(&upload_id, 1, Bytes::from_static(b"one"))
        .await
        .expect("upload part 1");
    store
        .upload_part(&upload_id, 3, Bytes::from_static(b"three"))
        .await
        .expect("upload part 3");

    let error = store
        .complete_multipart(&upload_id, &key, 3)
        .await
        .expect_err("缺片必须拒绝");
    match error {
        StorageError::PartMissing { missing_parts } => {
            assert_eq!(missing_parts, vec![2], "缺的必须恰好是 2 号片");
        }
        other => panic!("必须是 PART_MISSING：{other:?}"),
    }

    // 中止，别在服务端留下滞留分片。
    store.abort_multipart(&upload_id).await.expect("abort");
    assert!(
        store.list_parts(&upload_id).await.is_err(),
        "abort 后会话必须消失"
    );
}

/// abort 后服务端的分片上传被删除（再 complete 会失败，不会产出对象）。
#[tokio::test]
async fn abort_removes_the_server_side_upload() {
    let Some(store) = store_or_skip() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT");
        return;
    };
    store.ensure_bucket().await.expect("ensure_bucket");

    let key = unique_key("abort", "aborted.bin");
    let upload_id = uuid::Uuid::new_v4().to_string();
    store
        .create_multipart(&upload_id, &key, 2)
        .await
        .expect("create_multipart");
    store
        .upload_part(&upload_id, 1, Bytes::from_static(b"one"))
        .await
        .expect("upload part");
    store.abort_multipart(&upload_id).await.expect("abort");
    // 二次 abort 幂等。
    store.abort_multipart(&upload_id).await.expect("abort 幂等");

    assert!(
        store.complete_multipart(&upload_id, &key, 2).await.is_err(),
        "abort 后 complete 必须失败"
    );
    assert!(store.get(&key).await.is_err(), "abort 不得产出对象");
}

/// 凭据错误 → 明码 `Internal`（不是 404，也不是静默成功）。
#[tokio::test]
async fn wrong_credentials_are_rejected_explicitly() {
    let Some(mut config) = test_config() else {
        eprintln!("skipped: 需要 BASE_STORAGE_S3_TEST_ENDPOINT");
        return;
    };
    config = S3Config::new(
        config.region.clone(),
        config.endpoint.clone(),
        config.bucket.clone(),
        config.access_key.clone(),
        "definitely-not-the-secret".to_string(),
        config.use_tls,
    );
    let store = S3Store::new(config);
    let error = store
        .put("tests/creds/k", Bytes::from_static(b"x"))
        .await
        .expect_err("错凭据必须失败");
    let debug = format!("{error:?}");
    assert!(
        debug.contains("credentials") || debug.contains("rejected"),
        "必须是明码的凭据拒绝：{debug}"
    );
    // 不是被误判成「对象不存在」。
    assert!(
        !matches!(error, StorageError::ObjectNotFound { .. }),
        "403 不得映射成 404"
    );
}

/// 让 `ServiceError` 的 import 有用（错误也能被上层包一层）。
#[test]
fn the_storage_error_can_be_wrapped() {
    let wrapped: ServiceError = StorageError::Internal { reason: "probe" }.into();
    assert!(matches!(wrapped, ServiceError::Storage(_)));
}
