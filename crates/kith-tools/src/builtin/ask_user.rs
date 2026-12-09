use crate::tool::*;
use async_trait::async_trait;
use kith_protocol::event::UserQuestion;
use kith_protocol::ids::QuestionId;
use kith_protocol::permission::Risk;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

static QUESTION_SEQ: AtomicU64 = AtomicU64::new(0);

/// Ask the user an interactive clarifying question and wait for their answer (cancelable).
pub struct AskUserTool;

#[async_trait]
impl Tool for AskUserTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ask_user".into(),
            description: "Ask the user a question (with optional choices) and wait for their answer.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "options": {
                        "type": "array",
                        "items": { "type": "string" }
                    },
                    "allow_free_text": { "type": "boolean" }
                },
                "required": ["question"]
            }),
            // Runs exclusively so concurrent tool calls do not race around a user prompt.
            read_only: false,
        }
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let question = str_field(input, "question")?.trim();
        if question.is_empty() {
            return Err(ToolError::InvalidInput("`question` must not be empty".into()));
        }
        Ok(ActionAssessment {
            action: "session.ask_user".into(),
            resource: question.chars().take(120).collect(),
            risk: Risk::ReadOnly,
            summary: format!("Ask user: {}", question.chars().take(80).collect::<String>()),
        })
    }

    async fn call(&self, input: Value, ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let question = str_field(&input, "question")?.trim().to_owned();
        if question.is_empty() {
            return Err(ToolError::InvalidInput("`question` must not be empty".into()));
        }
        let options: Vec<String> = input
            .get("options")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let allow_free_text = input.get("allow_free_text").and_then(Value::as_bool).unwrap_or(true);

        let Some(broker) = &ctx.question_broker else {
            return Ok(ToolOutput::err("interactive user questions are unavailable in this session"));
        };

        let seq = QUESTION_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let req = UserQuestion {
            id: QuestionId::new(format!("q-{}-{seq}", ctx.session_id)),
            session_id: ctx.session_id.clone(),
            question,
            options,
            allow_free_text,
        };

        let answer = broker.ask_user(req, &ctx.cancel).await?;
        Ok(ToolOutput::ok(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::SessionId;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    struct StaticBroker(String);

    #[async_trait]
    impl UserQuestionBroker for StaticBroker {
        async fn ask_user(&self, _question: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError> {
            tokio::select! {
                _ = cancel.cancelled() => Err(ToolError::Cancelled),
                _ = tokio::task::yield_now() => Ok(self.0.clone()),
            }
        }
    }

    struct HangingBroker;

    #[async_trait]
    impl UserQuestionBroker for HangingBroker {
        async fn ask_user(&self, _question: UserQuestion, cancel: &CancellationToken) -> Result<String, ToolError> {
            cancel.cancelled().await;
            Err(ToolError::Cancelled)
        }
    }

    #[tokio::test]
    async fn returns_user_answer_or_handles_missing_broker_and_cancellation() {
        let ctx_no_broker = ToolContext::new(SessionId::new("s1"), ".".into(), CancellationToken::new());
        assert_eq!(
            AskUserTool.assess(&json!({"question": "Which branch?"}), &ctx_no_broker).unwrap().risk,
            Risk::ReadOnly
        );
        let unavailable = AskUserTool.call(json!({"question": "Which branch?"}), &ctx_no_broker).await.unwrap();
        assert!(unavailable.is_error);

        let ctx_ok = ToolContext::new(SessionId::new("s1"), ".".into(), CancellationToken::new())
            .with_question_broker(Arc::new(StaticBroker("main".into())));
        let out =
            AskUserTool.call(json!({"question": "Which branch?", "options": ["main", "dev"]}), &ctx_ok).await.unwrap();
        assert!(!out.is_error && out.content == "main");

        let cancel = CancellationToken::new();
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            c.cancel();
        });
        let ctx_cancel =
            ToolContext::new(SessionId::new("s1"), ".".into(), cancel).with_question_broker(Arc::new(HangingBroker));
        let err = AskUserTool.call(json!({"question": "Wait?"}), &ctx_cancel).await.unwrap_err();
        assert!(matches!(err, ToolError::Cancelled));
    }
}
