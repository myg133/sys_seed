//! 审计补写队列的真库用例（TD-092）。

mod common;

use platform_audit::outbox::PgAuditOutbox;
use platform_core::extension::audit::AuditEvent;

#[tokio::test]
async fn enqueue_claim_and_deliver_round_trip() {
    let fixture = common::setup().await;
    common::reset_audit(&fixture.admin_pool).await;

    let outbox = PgAuditOutbox::new(fixture.app_db.clone());
    let ctx = fixture.ctx_tenant_a();
    let mut event = AuditEvent::new(common::TENANT_A, "leave.request.submitted", "leave_request")
        .with_object_id("leave-outbox-1")
        .with_actor(common::USER_M);
    event.after = Some(serde_json::json!({ "status": "pending" }));

    outbox
        .enqueue_event(&ctx, &event)
        .await
        .expect("入队应成功");

    let claimed = outbox.claim(10).await.expect("领取应成功");
    let target = claimed
        .iter()
        .find(|item| item.event.object_id.as_deref() == Some("leave-outbox-1"))
        .expect("刚入队的事件应能被领取");
    assert_eq!(target.event.action, "leave.request.submitted");
    assert_eq!(target.event.tenant_id, common::TENANT_A);

    outbox
        .mark_delivered(target.id)
        .await
        .expect("标记成功应可用");
    let again = outbox.claim(10).await.expect("再次领取应成功");
    assert!(
        !again
            .iter()
            .any(|item| item.event.object_id.as_deref() == Some("leave-outbox-1")),
        "已补写的行不应再被领取"
    );

    let ids: Vec<String> = again
        .iter()
        .filter_map(|item| item.event.object_id.clone())
        .collect();
    let _ = ids;
}
