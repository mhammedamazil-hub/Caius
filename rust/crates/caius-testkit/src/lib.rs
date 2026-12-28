//! A scripted model provider, so tests never need a real model or key (TST-01).
#![forbid(unsafe_code)]

use async_trait::async_trait;
use caius_provider::*;
use futures::StreamExt;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub enum Step {
    Say(&'static str),
    Call(&'static str, Value),
    /// Several calls in one reply.
    Calls(Vec<(&'static str, Value)>),
    Fail(ProviderError),
    /// Emit text, then break the connection.
    Cut(&'static str),
    /// Never answer until cancelled.
    Hang,
}

#[derive(Default)]
pub struct FakeProvider {
    steps: Mutex<VecDeque<Step>>,
    pub seen: Mutex<Vec<ModelRequest>>,
    pub context_window: Option<u32>,
}

impl FakeProvider {
    pub fn new(steps: Vec<Step>) -> Self {
        Self { steps: Mutex::new(steps.into()), seen: Mutex::default(), context_window: Some(100_000) }
    }
    pub fn requests(&self) -> Vec<ModelRequest> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl ModelProvider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
        Ok(vec!["fake-1".into()])
    }
    async fn capabilities(&self, _: &str) -> Result<Capabilities, ProviderError> {
        Ok(Capabilities { tools: Some(true), context_window: self.context_window, ..Default::default() })
    }
    async fn stream(&self, r: ModelRequest, cancel: CancellationToken) -> Result<EventStream, ProviderError> {
        self.seen.lock().unwrap().push(r);
        let step = self.steps.lock().unwrap().pop_front().unwrap_or(Step::Say("(script ended)"));
        let usage = ModelEvent::Usage(caius_types::Usage { input_tokens: 10, output_tokens: 5, ..Default::default() });
        let call = |(name, input): (&str, Value)| {
            Ok(ModelEvent::ToolCall { id: caius_types::new_id(), name: name.into(), input: Ok(input) })
        };
        let mut ev: Vec<Result<ModelEvent, ProviderError>> = match step {
            Step::Say(t) => t.split_inclusive(' ').map(|w| Ok(ModelEvent::TextDelta(w.into()))).collect(),
            Step::Call(n, i) => vec![call((n, i))],
            Step::Calls(c) => c.into_iter().map(call).collect(),
            Step::Fail(e) => return Err(e),
            Step::Cut(t) => {
                return Ok(futures::stream::iter(vec![
                    Ok(ModelEvent::TextDelta(t.into())),
                    Err(ProviderError::Network("cut".into())),
                ])
                .boxed());
            }
            Step::Hang => {
                cancel.cancelled().await;
                return Err(ProviderError::Cancelled);
            }
        };
        ev.push(Ok(usage));
        ev.push(Ok(ModelEvent::Stop { truncated: false }));
        Ok(futures::stream::iter(ev).boxed())
    }
}
