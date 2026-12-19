use sqlx::Row;
use uuid::Uuid;

use crate::auth::now_unix;

pub const RETENTION_POLICY_SCHEMA: &str = "fio-retention-policy-v1";

pub async fn retention_policy_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
) -> Result<serde_json::Value, sqlx::Error> {
    let now = now_unix();
    let counts = sqlx::query(
        "SELECT count(*) FILTER (WHERE deleted_at_unix IS NOT NULL)::integer AS deleted_after_expiry,
                count(*) FILTER (WHERE state='expired' AND deleted_at_unix IS NULL)::integer AS expired_awaiting_delete,
                count(*) FILTER (WHERE state IN ('pending','active','quarantined') AND expires_at_unix <= $2)::integer AS due_for_expiry,
                count(*) FILTER (WHERE state IN ('pending','active','quarantined') AND expires_at_unix > $2)::integer AS retained_until_object_deadline
         FROM evidence_objects WHERE workspace_id=$1",
    )
    .bind(workspace_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;

    Ok(serde_json::json!({
        "schema": RETENTION_POLICY_SCHEMA,
        "cancellation_is_not_deletion": true,
        "evidence_object_bytes": {
            "action": "expire_then_delete_bytes_at_object_deadline",
            "deadline_basis": "expires_at_unix_fixed_when_object_created",
            "subscription_change_effect": "no_retroactive_extension_or_reduction",
            "counts": {
                "retained_until_object_deadline": counts.get::<i32, _>("retained_until_object_deadline"),
                "due_for_expiry": counts.get::<i32, _>("due_for_expiry"),
                "expired_awaiting_delete": counts.get::<i32, _>("expired_awaiting_delete"),
                "deleted_after_expiry": counts.get::<i32, _>("deleted_after_expiry"),
            },
        },
        "preview_access": {
            "action": "expire_or_revoke_access_without_deleting_delivery",
            "deadline_basis": "preview_session_expiry_or_owner_withdrawal",
            "files_already_received_recalled": false,
        },
        "workspace_operational_history": {
            "action": "preserve_after_cancellation_or_closure",
            "deletion_boundary": "separate_explicit_deletion_process_pending_f38",
        },
        "commercial_audit": {
            "action": "retain_immutable_financial_and_contractual_trail",
            "deletion_boundary": "not_removed_by_cancellation_or_preview_withdrawal",
        },
        "access_capabilities": {
            "action": "expire_or_revoke_without_exposing_secret_material",
        },
    }))
}
