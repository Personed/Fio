use sqlx::Row;
use uuid::Uuid;

use crate::auth::now_unix;

pub struct CheckSignalInput<'a> {
    pub project_id: Uuid,
    pub check_name: &'a str,
    pub sha: &'a str,
    pub conclusion: &'a str,
    pub url: Option<&'a str>,
    pub source_event_id: Uuid,
}

pub struct PushSignalInput<'a> {
    pub project_id: Uuid,
    pub branch: &'a str,
    pub sha: &'a str,
    pub source_event_id: Uuid,
}

struct WaitingGoal {
    goal_id: Uuid,
    version: i32,
    revision: i32,
    wait_condition: serde_json::Value,
}

pub async fn apply_check_signal_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    input: CheckSignalInput<'_>,
) -> Result<(), sqlx::Error> {
    if !matches!(
        input.conclusion,
        "success" | "failure" | "cancelled" | "timed_out" | "action_required"
    ) {
        return Ok(());
    }
    for goal in waiting_goals(tx, workspace_id, input.project_id).await? {
        let wait = &goal.wait_condition;
        if wait.get("event").and_then(|value| value.as_str()) != Some("github.check_run")
            || wait.get("check_name").and_then(|value| value.as_str()) != Some(input.check_name)
            || wait.get("sha").and_then(|value| value.as_str()) != Some(input.sha)
        {
            continue;
        }
        let criterion_key = wait
            .get("criterion_key")
            .and_then(|value| value.as_str())
            .unwrap_or("check")
            .to_string();
        let success = input.conclusion == "success";
        let result = if success { "proven" } else { "blocked" };
        let target_state = if success {
            "verifying"
        } else {
            "waiting_decision"
        };
        let signal_key = format!("check:{}:{}", input.check_name, input.sha);
        let proof = serde_json::json!({
            "check_name": input.check_name,
            "sha": input.sha,
            "conclusion": input.conclusion,
            "url": input.url,
            "evidence_scope": "check_especifico",
            "does_not_prove": ["teste_funcional", "revisao_independente", "publicacao"],
            "missing_proof": if success { serde_json::json!(["teste_funcional", "revisao_independente", "publicacao"]) } else { serde_json::json!(["check_especifico"]) },
            "next_revision": input.sha,
        });
        record_goal_signal(
            tx,
            workspace_id,
            &goal,
            &criterion_key,
            "github.check_run",
            &signal_key,
            Some(input.sha),
            input.project_id,
            result,
            "check",
            proof,
            input.source_event_id,
            target_state,
            if success {
                "check nomeado comprovado; demais provas continuam pendentes"
            } else {
                "check nomeado falhou; aguardando decisão para próxima revisão"
            },
        )
        .await?;
    }
    crate::plans::apply_check_signal_to_plan_waits_tx(
        tx,
        workspace_id,
        input.project_id,
        input.check_name,
        input.sha,
        input.conclusion,
        input.url,
    )
    .await?;
    Ok(())
}

pub async fn apply_push_signal_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    input: PushSignalInput<'_>,
) -> Result<(), sqlx::Error> {
    let default_branch =
        sqlx::query("SELECT default_branch FROM projects WHERE workspace_id = $1 AND id = $2")
            .bind(workspace_id)
            .bind(input.project_id)
            .fetch_optional(&mut **tx)
            .await?
            .map(|row| row.get::<String, _>("default_branch"));
    if default_branch.as_deref() != Some(input.branch) {
        return Ok(());
    }
    for goal in waiting_goals(tx, workspace_id, input.project_id).await? {
        let wait = &goal.wait_condition;
        if wait.get("event").and_then(|value| value.as_str()) != Some("github.check_run") {
            continue;
        }
        let Some(watched_sha) = wait.get("sha").and_then(|value| value.as_str()) else {
            continue;
        };
        if watched_sha == input.sha {
            continue;
        }
        let criterion_key = wait
            .get("criterion_key")
            .and_then(|value| value.as_str())
            .unwrap_or("check")
            .to_string();
        let signal_key = format!("revision:{}:substituida-por:{}", watched_sha, input.sha);
        let proof = serde_json::json!({
            "watched_sha": watched_sha,
            "replacement_sha": input.sha,
            "branch": input.branch,
            "reason": "revisão observada substituída no branch padrão",
            "next_revision": input.sha,
            "missing_proof": ["check_especifico", "teste_funcional", "revisao_independente", "publicacao"],
        });
        record_goal_signal(
            tx,
            workspace_id,
            &goal,
            &criterion_key,
            "github.push",
            &signal_key,
            Some(input.sha),
            input.project_id,
            "outdated",
            "check",
            proof,
            input.source_event_id,
            "waiting_decision",
            "revisão substituída; aguardando decisão sobre a próxima revisão",
        )
        .await?;
    }
    Ok(())
}

async fn waiting_goals(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    project_id: Uuid,
) -> Result<Vec<WaitingGoal>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT goal.id, goal.version, revision.revision, revision.interpretation
         FROM goals goal
         JOIN LATERAL (
           SELECT revision.revision, revision.interpretation
           FROM goal_revisions revision
           WHERE revision.workspace_id = goal.workspace_id
             AND revision.goal_id = goal.id
           ORDER BY revision.revision DESC
           LIMIT 1
         ) revision ON true
         JOIN goal_projects project_link
           ON project_link.workspace_id = goal.workspace_id
          AND project_link.goal_id = goal.id
          AND project_link.revision = revision.revision
          AND project_link.role = 'target'
         WHERE goal.workspace_id = $1
           AND project_link.project_id = $2
           AND goal.state = 'waiting_event'",
    )
    .bind(workspace_id)
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let interpretation = row.get::<serde_json::Value, _>("interpretation");
            let wait_condition = interpretation.get("wait_condition").cloned()?;
            if wait_condition.get("type").and_then(|value| value.as_str()) != Some("event") {
                return None;
            }
            Some(WaitingGoal {
                goal_id: row.get("id"),
                version: row.get("version"),
                revision: row.get("revision"),
                wait_condition,
            })
        })
        .collect())
}

#[allow(clippy::too_many_arguments)]
async fn record_goal_signal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    workspace_id: Uuid,
    goal: &WaitingGoal,
    criterion_key: &str,
    signal_type: &str,
    signal_key: &str,
    sha: Option<&str>,
    project_id: Uuid,
    result: &str,
    evidence_kind: &str,
    proof: serde_json::Value,
    source_event_id: Uuid,
    target_state: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO goal_signal_results
         (workspace_id, id, goal_id, revision, criterion_key, signal_type, signal_key, sha,
          result, evidence_kind, proof, source_event_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (workspace_id, goal_id, criterion_key, signal_key) DO NOTHING",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(goal.goal_id)
    .bind(goal.revision)
    .bind(criterion_key)
    .bind(signal_type)
    .bind(signal_key)
    .bind(sha)
    .bind(result)
    .bind(evidence_kind)
    .bind(&proof)
    .bind(source_event_id)
    .execute(&mut **tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(());
    }
    let new_version = goal.version + 1;
    let updated = sqlx::query(
        "UPDATE goals SET state = $4, version = $5, updated_at = now()
         WHERE workspace_id = $1 AND id = $2 AND version = $3 AND state = 'waiting_event'",
    )
    .bind(workspace_id)
    .bind(goal.goal_id)
    .bind(goal.version)
    .bind(target_state)
    .bind(new_version)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    sqlx::query(
        "INSERT INTO goal_history (workspace_id, id, goal_id, revision, from_state, to_state, actor_user_id, reason, payload)
         VALUES ($1, $2, $3, $4, 'waiting_event', $5, NULL, $6, $7)",
    )
    .bind(workspace_id)
    .bind(Uuid::new_v4())
    .bind(goal.goal_id)
    .bind(goal.revision)
    .bind(target_state)
    .bind(reason)
    .bind(serde_json::json!({
        "signal_type": signal_type,
        "signal_key": signal_key,
        "result": result,
        "proof": proof,
        "observed_at_unix": now_unix(),
        "model_invocations": 0,
    }))
    .execute(&mut **tx)
    .await?;
    crate::goal_dependencies::apply_dependency_signal_tx(
        tx,
        workspace_id,
        goal.goal_id,
        goal.revision,
        project_id,
        criterion_key,
        signal_type,
        signal_key,
        result,
        source_event_id,
    )
    .await?;
    Ok(())
}
