//! Canonical Rust-first turn state machine.

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    CancellationToken, Clock, ContextError, ContextPipeline, ContextPortability, ContextRequest,
    ConversationPort, DelegatedStateReference, DurabilityPort, EngineCheckpoint, EngineEvent,
    EngineEventKind, EnginePermissionDecision, EngineToolRequest, EngineToolResult,
    FinalOutputPolicyRequest, HostPolicyPort, HostPolicyRequest, IdGenerator,
    InvocationContextState, ModelInvocationRequest, ModelInvocationResponse, ModelPort,
    ModelReconciliationState, ModelStreamPort, PermissionPort, PortError, PostCommitPort,
    ResumeContext, RetryPolicyError, RetryPolicyPort, RetryPolicyRequest, ToolOutcome, ToolPort,
};
use crate::types::Message;

/// Terminal semantic status for a canonical turn. The generated cross-runtime
/// contract is consumed directly; `TurnStatus` is a thin alias.
pub use crate::model::{EngineTurnStatus, EngineTurnStatus as TurnStatus};

/// Request accepted by the canonical turn engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEngineRequest {
    pub session_id: String,
    pub turn_id: String,
    /// Stable identifier of this engine run. Empty means the engine assigns one at run start.
    #[serde(default)]
    pub run_id: String,
    /// Run identifier of the parent run when this run was delegated.
    #[serde(default)]
    pub parent_run_id: Option<String>,
    /// Zero-based delegation nesting depth; 0 for a top-level run.
    #[serde(default)]
    pub delegation_depth: i32,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub inputs: Value,
    pub max_iterations: usize,
    pub max_model_attempts: usize,
    /// Iteration to execute first. Non-zero values are used when resuming a checkpoint.
    pub start_iteration: usize,
    /// Last committed event sequence before this run.
    pub initial_sequence: u64,
    pub stable_prefix_messages: usize,
    pub portability: ContextPortability,
    #[serde(default)]
    pub delegated_state: Vec<DelegatedStateReference>,
    pub active_invocation_id: Option<String>,
    #[serde(default)]
    pub pending_tool_requests: Vec<EngineToolRequest>,
    #[serde(default)]
    pub completed_tool_results: Vec<EngineToolResult>,
    #[serde(default)]
    pub completed_model_iterations: usize,
    #[serde(default)]
    pub reconciliation_required: bool,
    #[serde(default)]
    pub model_reconciliation: Option<ModelReconciliationState>,
    pub pending_output: Option<Value>,
    #[serde(default)]
    pub final_output_ready: bool,
    pub pending_model_response: Option<ModelInvocationResponse>,
    #[serde(default)]
    pub policy_applied_for_iteration: bool,
    pub reconciliation_resolution: Option<EngineToolResult>,
    #[serde(default)]
    pub model_reconciliation_resolution: Option<ModelInvocationResponse>,
}

impl TurnEngineRequest {
    pub fn new(
        session_id: impl Into<String>,
        turn_id: impl Into<String>,
        messages: Vec<Message>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            turn_id: turn_id.into(),
            run_id: String::new(),
            parent_run_id: None,
            delegation_depth: 0,
            stable_prefix_messages: messages.len(),
            messages,
            inputs: Value::Null,
            max_iterations: 10,
            max_model_attempts: 3,
            start_iteration: 0,
            initial_sequence: 0,
            portability: ContextPortability::Portable,
            delegated_state: Vec::new(),
            active_invocation_id: None,
            pending_tool_requests: Vec::new(),
            completed_tool_results: Vec::new(),
            completed_model_iterations: 0,
            reconciliation_required: false,
            model_reconciliation: None,
            pending_output: None,
            final_output_ready: false,
            pending_model_response: None,
            policy_applied_for_iteration: false,
            reconciliation_resolution: None,
            model_reconciliation_resolution: None,
        }
    }

    /// Resume while continuing a journal whose tail may follow the checkpoint.
    pub fn resume_from(
        checkpoint: &EngineCheckpoint,
        max_iterations: usize,
        last_journal_sequence: u64,
    ) -> Self {
        Self {
            session_id: checkpoint.session_id.clone(),
            turn_id: checkpoint.turn_id.clone(),
            run_id: checkpoint.run_id.clone(),
            parent_run_id: checkpoint.parent_run_id.clone(),
            delegation_depth: checkpoint.delegation_depth,
            stable_prefix_messages: checkpoint.stable_prefix_messages as usize,
            messages: checkpoint.messages.clone(),
            inputs: checkpoint.inputs.clone().unwrap_or(Value::Null),
            max_iterations,
            max_model_attempts: 3,
            start_iteration: if checkpoint.resume_same_iteration {
                checkpoint.iteration as usize
            } else if checkpoint
                .pending_tool_requests
                .as_ref()
                .is_none_or(|requests| requests.is_empty())
                && checkpoint.pending_model_response.is_none()
                && !checkpoint.final_output_ready
                && !checkpoint.reconciliation_required
            {
                checkpoint.iteration as usize + 1
            } else {
                checkpoint.iteration as usize
            },
            initial_sequence: last_journal_sequence.max(checkpoint.last_sequence as u64),
            portability: checkpoint.context_state.portability,
            delegated_state: checkpoint
                .context_state
                .delegated_state
                .clone()
                .unwrap_or_default(),
            active_invocation_id: checkpoint.active_invocation_id.clone(),
            pending_tool_requests: checkpoint.pending_tool_requests.clone().unwrap_or_default(),
            completed_tool_results: checkpoint
                .completed_tool_results
                .clone()
                .unwrap_or_default(),
            completed_model_iterations: checkpoint.completed_model_iterations as usize,
            reconciliation_required: checkpoint.reconciliation_required,
            model_reconciliation: checkpoint.model_reconciliation.clone(),
            pending_output: checkpoint.pending_output.clone(),
            final_output_ready: checkpoint.final_output_ready,
            pending_model_response: checkpoint.pending_model_response.clone(),
            policy_applied_for_iteration: checkpoint.policy_applied_for_iteration,
            reconciliation_resolution: None,
            model_reconciliation_resolution: None,
        }
    }

    /// Resume after the host resolves an indeterminate tool effect.
    pub fn resume_after_reconciliation(
        checkpoint: &EngineCheckpoint,
        max_iterations: usize,
        last_journal_sequence: u64,
        resolved_result: EngineToolResult,
    ) -> Result<Self, TurnEngineError> {
        if !checkpoint.reconciliation_required {
            return Err(TurnEngineError::InvalidRequest(
                "checkpoint does not require reconciliation".to_string(),
            ));
        }
        if checkpoint.model_reconciliation.is_some() {
            return Err(TurnEngineError::InvalidRequest(
                "checkpoint requires model reconciliation, not tool reconciliation".to_string(),
            ));
        }
        if resolved_result.outcome == ToolOutcome::Indeterminate {
            return Err(TurnEngineError::InvalidRequest(
                "resolved tool result must have a determinate outcome".to_string(),
            ));
        }

        let mut resolved = checkpoint.clone();
        let existing = resolved
            .completed_tool_results
            .get_or_insert_with(Vec::new)
            .iter_mut()
            .find(|result| result.request_id == resolved_result.request_id)
            .ok_or_else(|| {
                TurnEngineError::InvalidRequest(format!(
                    "checkpoint does not contain indeterminate tool request '{}'",
                    resolved_result.request_id
                ))
            })?;
        if existing.outcome != ToolOutcome::Indeterminate {
            return Err(TurnEngineError::InvalidRequest(format!(
                "tool request '{}' is already determinate",
                resolved_result.request_id
            )));
        }
        *existing = resolved_result.clone();
        if resolved.pending_model_response.is_none() {
            let message = resolved
                .messages
                .iter_mut()
                .find(|message| {
                    message.metadata.get("tool_call_id").and_then(Value::as_str)
                        == Some(resolved_result.request_id.as_str())
                })
                .ok_or_else(|| {
                    TurnEngineError::InvalidRequest(format!(
                        "checkpoint is missing the tool result message for '{}'",
                        resolved_result.request_id
                    ))
                })?;
            *message =
                Message::tool_result(&resolved_result.request_id, resolved_result.model_text());
        }
        resolved.reconciliation_required = false;

        let mut request = Self::resume_from(&resolved, max_iterations, last_journal_sequence);
        request.reconciliation_resolution = Some(resolved_result);
        Ok(request)
    }

    /// Resume after the host resolves an indeterminate model invocation.
    pub fn resume_after_model_reconciliation(
        checkpoint: &EngineCheckpoint,
        max_iterations: usize,
        last_journal_sequence: u64,
        resolved_response: ModelInvocationResponse,
    ) -> Result<Self, TurnEngineError> {
        if !checkpoint.reconciliation_required {
            return Err(TurnEngineError::InvalidRequest(
                "checkpoint does not require reconciliation".to_string(),
            ));
        }
        let reconciliation = checkpoint.model_reconciliation.as_ref().ok_or_else(|| {
            TurnEngineError::InvalidRequest(
                "checkpoint requires tool reconciliation, not model reconciliation".to_string(),
            )
        })?;
        if checkpoint.active_invocation_id.as_deref() != Some(reconciliation.invocation_id.as_str())
        {
            return Err(TurnEngineError::InvalidRequest(
                "model reconciliation identity does not match the active invocation".to_string(),
            ));
        }

        let mut request = Self::resume_from(checkpoint, max_iterations, last_journal_sequence);
        request.start_iteration = checkpoint.iteration as usize;
        request.reconciliation_required = false;
        request.model_reconciliation_resolution = Some(resolved_response);
        Ok(request)
    }

    /// Set the stable run identifier for this run. An empty value lets the engine
    /// assign one at run start.
    pub fn with_run_id(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = run_id.into();
        self
    }

    /// Mark this run as delegated from a parent run, carrying the parent run
    /// identifier and nesting one level deeper than the parent.
    pub fn delegated_under(
        mut self,
        parent_run_id: impl Into<String>,
        parent_delegation_depth: i32,
    ) -> Self {
        self.parent_run_id = Some(parent_run_id.into());
        self.delegation_depth = parent_delegation_depth.saturating_add(1);
        self
    }

    /// Build a resume request from the durable generated [`ResumeContext`].
    ///
    /// Consumes the checkpoint, the iteration and model-attempt budgets, and the
    /// journal tail the record carries. Unlike the ad-hoc [`resume_from`] entry,
    /// this threads `maxModelAttempts` from the durable record rather than
    /// defaulting it. Use the reconciliation variants when the checkpoint is
    /// blocked pending a resolved model or tool outcome.
    ///
    /// [`resume_from`]: TurnEngineRequest::resume_from
    pub fn from_resume(resume: &ResumeContext) -> Self {
        let mut request = Self::resume_from(
            &resume.checkpoint,
            resume.max_iterations.max(0) as usize,
            resume.resume_sequence().max(0) as u64,
        );
        request.apply_resume_attempts(resume);
        request
    }

    /// Build a resume request from a [`ResumeContext`] after the host resolves an
    /// indeterminate tool effect recorded in the checkpoint.
    pub fn from_resume_after_reconciliation(
        resume: &ResumeContext,
        resolved_result: EngineToolResult,
    ) -> Result<Self, TurnEngineError> {
        let mut request = Self::resume_after_reconciliation(
            &resume.checkpoint,
            resume.max_iterations.max(0) as usize,
            resume.resume_sequence().max(0) as u64,
            resolved_result,
        )?;
        request.apply_resume_attempts(resume);
        Ok(request)
    }

    /// Build a resume request from a [`ResumeContext`] after the host resolves an
    /// indeterminate model invocation recorded in the checkpoint.
    pub fn from_resume_after_model_reconciliation(
        resume: &ResumeContext,
        resolved_response: ModelInvocationResponse,
    ) -> Result<Self, TurnEngineError> {
        let mut request = Self::resume_after_model_reconciliation(
            &resume.checkpoint,
            resume.max_iterations.max(0) as usize,
            resume.resume_sequence().max(0) as u64,
            resolved_response,
        )?;
        request.apply_resume_attempts(resume);
        Ok(request)
    }

    fn apply_resume_attempts(&mut self, resume: &ResumeContext) {
        if resume.max_model_attempts > 0 {
            self.max_model_attempts = resume.max_model_attempts as usize;
        }
    }
}

/// Final committed turn data supplied to post-commit effects. The generated
/// cross-runtime contract is consumed directly.
pub use crate::model::TurnCommit;

/// Result returned by the canonical turn engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEngineResult {
    pub commit: TurnCommit,
    pub snapshots: Vec<super::ModelInvocationContextSnapshot>,
    pub tool_results: Vec<EngineToolResult>,
    /// A non-fatal post-commit failure. The turn itself remains committed.
    pub post_commit_error: Option<String>,
}

/// Errors that prevent the engine from producing a committed turn result.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TurnEngineError {
    #[error(transparent)]
    Context(#[from] ContextError),
    #[error("{stage} failed: {source}")]
    Port {
        stage: &'static str,
        #[source]
        source: PortError,
    },
    #[error("invalid turn request: {0}")]
    InvalidRequest(String),
    #[error("{stage} durability failed after effect '{request_id}': {source}")]
    RecoveryRequired {
        stage: &'static str,
        request_id: String,
        checkpoint: Box<EngineCheckpoint>,
        tool_results: Vec<EngineToolResult>,
        #[source]
        source: Box<PortError>,
    },
}

/// Runtime-local effects used by the canonical state machine.
pub struct TurnEngineEffects {
    pub model: Arc<dyn ModelPort>,
    pub stream: Arc<dyn ModelStreamPort>,
    pub policy: Arc<dyn HostPolicyPort>,
    pub retry: Arc<dyn RetryPolicyPort>,
    pub conversation: Arc<dyn ConversationPort>,
    pub permission: Arc<dyn PermissionPort>,
    pub tools: Arc<dyn ToolPort>,
    pub durability: Arc<dyn DurabilityPort>,
    pub post_commit: Arc<dyn PostCommitPort>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
}

/// Heap-allocated future for terminal turn steps; see [TurnEngine::commit_success].
type TurnFuture<'a> =
    Pin<Box<dyn Future<Output = Result<TurnEngineResult, TurnEngineError>> + Send + 'a>>;

/// Outcome of one step of [TurnEngine::run]: keep looping with the updated
/// state, or stop with the committed result.
type TurnStepResult = Result<ControlFlow<TurnEngineResult, TurnState>, TurnEngineError>;
type StepFuture<'a> = Pin<Box<dyn Future<Output = TurnStepResult> + Send + 'a>>;

/// One canonical orchestration loop for both live and deterministic execution.
pub struct TurnEngine {
    context: ContextPipeline,
    effects: TurnEngineEffects,
}

impl TurnEngine {
    pub fn new(context: ContextPipeline, effects: TurnEngineEffects) -> Self {
        Self { context, effects }
    }

    /// Resume an interrupted turn from the durable generated [`ResumeContext`].
    ///
    /// Consumes the record directly so a host round-trips the same persisted
    /// resume state the engine's checkpoints produce, without duplicating a
    /// committed model or tool effect.
    pub async fn resume(
        &self,
        resume: ResumeContext,
        cancellation: CancellationToken,
    ) -> Result<TurnEngineResult, TurnEngineError> {
        self.run(TurnEngineRequest::from_resume(&resume), cancellation)
            .await
    }

    /// Start [`TurnEngine::run`] on the heap so callers' async frames do not
    /// embed the engine's state machine (keeps debug-build stacks shallow).
    pub(crate) fn run_boxed(
        &self,
        request: TurnEngineRequest,
        cancellation: CancellationToken,
    ) -> TurnFuture<'_> {
        Box::pin(self.run(request, cancellation))
    }
    pub async fn run(
        &self,
        request: TurnEngineRequest,
        cancellation: CancellationToken,
    ) -> Result<TurnEngineResult, TurnEngineError> {
        self.validate_request(&request)?;
        let mut request = request;
        if request.run_id.is_empty() {
            request.run_id = self.effects.ids.next_id("run");
        }
        let state = TurnState::new(request);
        let mut state = match self.start(state, &cancellation).await? {
            ControlFlow::Continue(state) => state,
            ControlFlow::Break(result) => return Ok(result),
        };
        while state.iteration < state.max_iterations {
            if cancellation.is_cancelled() {
                return self.commit_cancelled(state, &cancellation).await;
            }
            state = match self.next_step(state, &cancellation).await? {
                ControlFlow::Continue(state) => state,
                ControlFlow::Break(result) => return Ok(result),
            };
        }

        self.commit_failed(
            state,
            "max_iterations",
            "Maximum model iterations reached",
            &cancellation,
        )
        .await
    }

    // `run` drives the turn through `start` and `next_step`. Both build the
    // step's state machine here and move it to the heap, so the loop in `run`
    // only holds a pointer; see `TurnFuture` for why that matters.
    fn start<'a>(
        &'a self,
        state: TurnState,
        cancellation: &'a CancellationToken,
    ) -> StepFuture<'a> {
        Box::pin(self.start_step(state, cancellation))
    }

    fn next_step<'a>(
        &'a self,
        state: TurnState,
        cancellation: &'a CancellationToken,
    ) -> StepFuture<'a> {
        if state.pending_tool_requests.is_empty() && state.pending_model_response.is_some() {
            Box::pin(self.tool_exchange_step(state, cancellation))
        } else if !state.pending_tool_requests.is_empty() {
            Box::pin(self.tool_step(state, cancellation))
        } else {
            Box::pin(self.model_step(state, cancellation))
        }
    }
    /// Emit the turn start and resolve any durable reconciliation carried by the request.
    async fn start_step(
        &self,
        mut state: TurnState,
        cancellation: &CancellationToken,
    ) -> TurnStepResult {
        let max_iterations = state.max_iterations;
        let start_iteration = state.iteration;
        let inputs = state.inputs.clone();
        self.emit(
            &mut state,
            EngineEventKind::Turn_started,
            None,
            None,
            json!({
                "maxIterations": max_iterations,
                "startIteration": start_iteration,
                "inputs": inputs,
            }),
        )
        .await?;

        if let Some(response) = state.model_reconciliation_resolution.take() {
            let reconciliation = state.model_reconciliation.clone().ok_or_else(|| {
                TurnEngineError::InvalidRequest(
                    "model reconciliation response is missing durable reconciliation state"
                        .to_string(),
                )
            })?;
            state.reconciliation_required = false;
            state.model_reconciliation = None;
            if let Err(message) =
                state.apply_model_response(&reconciliation.invocation_id, &response)
            {
                return self
                    .commit_failed(state, "provider_state_error", &message, cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            self.persist_model_reconciliation(
                &mut state,
                &reconciliation.invocation_id,
                &reconciliation,
                &response,
            )
            .await?;
        }

        if let Some(resolution) = state.reconciliation_resolution.take() {
            self.persist_reconciliation(&mut state, &resolution).await?;
        }

        if state.reconciliation_required {
            return self
                .commit_reconciliation(
                    state,
                    "effect_outcome_unknown",
                    "Checkpoint requires explicit effect reconciliation",
                    cancellation,
                )
                .await
                .map(ControlFlow::Break);
        }

        if state.final_output_ready {
            if cancellation.is_cancelled() {
                return self
                    .commit_cancelled(state, cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            state.output = state.pending_output.clone();
            return self
                .apply_final_policy(state, cancellation)
                .await
                .map(ControlFlow::Break);
        }
        Ok(ControlFlow::Continue(state))
    }

    /// Record a completed tool batch in the conversation before the next model call.
    async fn tool_exchange_step(
        &self,
        mut state: TurnState,
        cancellation: &CancellationToken,
    ) -> TurnStepResult {
        let invocation_id = state
            .active_invocation_id
            .clone()
            .unwrap_or_else(|| self.effects.ids.next_id("invocation"));
        let results = match self.finalize_tool_exchange(&mut state) {
            Ok(results) => results,
            Err(error) => {
                return self
                    .commit_failed(
                        state,
                        "conversation_format_error",
                        &error.to_string(),
                        cancellation,
                    )
                    .await
                    .map(ControlFlow::Break);
            }
        };
        self.persist_tool_exchange(&mut state, &invocation_id, &results)
            .await?;
        state.active_invocation_id = None;
        state.iteration += 1;
        Ok(ControlFlow::Continue(state))
    }

    /// Execute the next pending tool request.
    async fn tool_step(
        &self,
        mut state: TurnState,
        cancellation: &CancellationToken,
    ) -> TurnStepResult {
        let invocation_id = state
            .active_invocation_id
            .clone()
            .unwrap_or_else(|| self.effects.ids.next_id("invocation"));
        let tool_request = state.pending_tool_requests.remove(0);
        let tool_result = match self
            .execute_tool(&mut state, &invocation_id, &tool_request, cancellation)
            .await
        {
            Ok(result) => result,
            Err(ExecuteToolError::Cancelled) => {
                return self
                    .commit_cancelled(state, cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            Err(ExecuteToolError::Permission(source)) => {
                return self
                    .commit_failed(state, "permission_error", &source.to_string(), cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            Err(ExecuteToolError::Configuration(source)) => {
                return self
                    .commit_failed(
                        state,
                        "tool_configuration_error",
                        &source.to_string(),
                        cancellation,
                    )
                    .await
                    .map(ControlFlow::Break);
            }
            Err(ExecuteToolError::Engine(error)) => return Err(error),
        };
        let outcome_unknown = tool_result.outcome == ToolOutcome::Indeterminate;
        state.tool_results.push(tool_result);
        if state.pending_model_response.is_none() {
            // Backward-compatible recovery for checkpoints written before
            // conversation-batch state became explicit.
            let result = state
                .tool_results
                .last()
                .expect("tool result was just appended");
            state
                .messages
                .push(Message::tool_result(&tool_request.id, result.model_text()));
        }
        self.persist_tool_result(&mut state, &invocation_id, &tool_request)
            .await?;
        if outcome_unknown {
            return self
                .commit_reconciliation(
                    state,
                    "effect_outcome_unknown",
                    "Tool effect outcome is unknown and requires reconciliation",
                    cancellation,
                )
                .await
                .map(ControlFlow::Break);
        }
        if state.pending_tool_requests.is_empty() && state.pending_model_response.is_none() {
            state.active_invocation_id = None;
            state.iteration += 1;
        }
        Ok(ControlFlow::Continue(state))
    }

    /// Apply host policy, prepare context, and invoke the model once (with retries).
    async fn model_step(
        &self,
        mut state: TurnState,
        cancellation: &CancellationToken,
    ) -> TurnStepResult {
        let invocation_id = self.effects.ids.next_id("invocation");
        if state.policy_applied_for_iteration {
            state.policy_applied_for_iteration = false;
        } else {
            let policy_request = HostPolicyRequest {
                session_id: state.session_id.clone(),
                turn_id: state.turn_id.clone(),
                iteration: state.iteration as i32,
                messages: state.messages.clone(),
                stable_prefix_messages: state.stable_prefix_messages as i32,
                inputs: Some(state.inputs.clone()),
            };
            let policy_result = match self
                .effects
                .policy
                .before_model(policy_request, cancellation)
                .await
            {
                Ok(result) => result,
                Err(error) => {
                    return self
                        .commit_failed(state, &error.error_kind, &error.message, cancellation)
                        .await
                        .map(ControlFlow::Break);
                }
            };
            if cancellation.is_cancelled() {
                return self
                    .commit_cancelled(state, cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            if policy_result.stable_prefix_messages < 0
                || policy_result.stable_prefix_messages as usize > policy_result.messages.len()
            {
                return self
                    .commit_failed(
                        state,
                        "policy_error",
                        "host policy stable prefix exceeds rewritten message count",
                        cancellation,
                    )
                    .await
                    .map(ControlFlow::Break);
            }
            let policy_changed = state.messages != policy_result.messages
                || state.stable_prefix_messages != policy_result.stable_prefix_messages as usize;
            if policy_changed {
                state.messages = policy_result.messages;
                state.stable_prefix_messages = policy_result.stable_prefix_messages as usize;
                self.persist_policy_update(&mut state, &invocation_id, policy_result.metadata)
                    .await?;
                state.policy_applied_for_iteration = false;
            }
        }
        let snapshot = match self
            .context
            .prepare(&ContextRequest {
                session_id: state.session_id.clone(),
                turn_id: state.turn_id.clone(),
                invocation_id: invocation_id.clone(),
                iteration: state.iteration as i32,
                messages: state.messages.clone(),
                stable_prefix_messages: state.stable_prefix_messages.min(state.messages.len())
                    as i32,
                context_state: InvocationContextState {
                    portability: state.portability,
                    delegated_state: Some(state.delegated_state.clone()),
                },
                inputs: Some(state.inputs.clone()),
            })
            .await
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                return self
                    .commit_failed(state, "context_error", &error.to_string(), cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
        };
        let iteration = state.iteration;
        self.emit(
            &mut state,
            EngineEventKind::Context_prepared,
            Some(&invocation_id),
            Some(iteration),
            serde_json::to_value(&snapshot).unwrap_or(Value::Null),
        )
        .await?;
        state.snapshots.push(snapshot.clone());

        if cancellation.is_cancelled() {
            return self
                .commit_cancelled(state, cancellation)
                .await
                .map(ControlFlow::Break);
        }

        let model_request = ModelInvocationRequest { context: snapshot };
        state.active_invocation_id = Some(invocation_id.clone());
        let mut attempt = 0usize;
        let model_response = loop {
            if cancellation.is_cancelled() {
                return self
                    .commit_cancelled(state, cancellation)
                    .await
                    .map(ControlFlow::Break);
            }
            self.emit(
                &mut state,
                EngineEventKind::Model_invocation_started,
                Some(&invocation_id),
                Some(iteration),
                json!({
                    "snapshotId": model_request.context.id,
                    "attempt": attempt,
                    "messageCount": model_request.context.messages.len(),
                }),
            )
            .await?;
            match self
                .effects
                .model
                .invoke(&model_request, cancellation, self.effects.stream.as_ref())
                .await
            {
                Ok(response) => break response,
                Err(source) => {
                    if cancellation.is_cancelled() {
                        return self
                            .commit_cancelled(state, cancellation)
                            .await
                            .map(ControlFlow::Break);
                    }
                    attempt += 1;
                    let outcome_unknown = source.outcome_unknown;
                    let non_retryable = !outcome_unknown && !source.retryable;
                    let exhausted =
                        outcome_unknown || non_retryable || attempt >= state.max_model_attempts;
                    let reason = source.to_string();
                    self.emit(
                        &mut state,
                        EngineEventKind::Model_invocation_failed,
                        Some(&invocation_id),
                        Some(iteration),
                        json!({
                            "attempt": attempt - 1,
                            "exhausted": exhausted,
                            "retryable": !non_retryable,
                            "outcomeUnknown": outcome_unknown,
                            "message": reason,
                        }),
                    )
                    .await?;
                    if outcome_unknown {
                        state.reconciliation_required = true;
                        state.model_reconciliation = Some(ModelReconciliationState {
                            invocation_id: invocation_id.clone(),
                            request: model_request.clone(),
                            failed_attempt: (attempt - 1) as i32,
                            message: reason.clone(),
                            metadata: source.metadata.clone(),
                        });
                        self.persist_model_reconciliation_required(&mut state, &invocation_id)
                            .await?;
                        return self
                            .commit_reconciliation(
                                state,
                                "model_outcome_unknown",
                                &reason,
                                cancellation,
                            )
                            .await
                            .map(ControlFlow::Break);
                    }
                    if non_retryable {
                        return self
                            .commit_failed(state, "model_non_retryable", &reason, cancellation)
                            .await
                            .map(ControlFlow::Break);
                    }
                    if exhausted {
                        return self
                            .commit_failed(state, "model_error", &reason, cancellation)
                            .await
                            .map(ControlFlow::Break);
                    }
                    match self
                        .effects
                        .retry
                        .backoff(
                            &RetryPolicyRequest {
                                failed_attempts: attempt as i32,
                                next_attempt: (attempt + 1) as i32,
                                max_attempts: state.max_model_attempts as i32,
                                reason,
                            },
                            cancellation,
                        )
                        .await
                    {
                        Ok(()) => {}
                        Err(RetryPolicyError::Cancelled) => {
                            return self
                                .commit_cancelled(state, cancellation)
                                .await
                                .map(ControlFlow::Break);
                        }
                        Err(RetryPolicyError::Failed(source)) => {
                            return self
                                .commit_failed(
                                    state,
                                    "retry_policy_error",
                                    &source.to_string(),
                                    cancellation,
                                )
                                .await
                                .map(ControlFlow::Break);
                        }
                    }
                    if cancellation.is_cancelled() {
                        return self
                            .commit_cancelled(state, cancellation)
                            .await
                            .map(ControlFlow::Break);
                    }
                }
            }
        };
        state.model_reconciliation = None;
        state.reconciliation_required = false;
        if let Err(message) = state.apply_model_response(&invocation_id, &model_response) {
            return self
                .commit_failed(state, "provider_state_error", &message, cancellation)
                .await
                .map(ControlFlow::Break);
        }
        self.persist_model_response(&mut state, &invocation_id, &model_response)
            .await?;

        if cancellation.is_cancelled() {
            return self
                .commit_cancelled(state, cancellation)
                .await
                .map(ControlFlow::Break);
        }

        if state.final_output_ready {
            state.output = state.pending_output.clone();
            return self
                .apply_final_policy(state, cancellation)
                .await
                .map(ControlFlow::Break);
        }
        Ok(ControlFlow::Continue(state))
    }

    fn validate_request(&self, request: &TurnEngineRequest) -> Result<(), TurnEngineError> {
        if request.session_id.is_empty() {
            return Err(TurnEngineError::InvalidRequest(
                "session_id is required".to_string(),
            ));
        }
        if request.turn_id.is_empty() {
            return Err(TurnEngineError::InvalidRequest(
                "turn_id is required".to_string(),
            ));
        }
        if request.max_model_attempts == 0 {
            return Err(TurnEngineError::InvalidRequest(
                "max_model_attempts must be greater than zero".to_string(),
            ));
        }
        if request.start_iteration > request.max_iterations {
            return Err(TurnEngineError::InvalidRequest(
                "start_iteration must not exceed max_iterations".to_string(),
            ));
        }
        if request.stable_prefix_messages > request.messages.len() {
            return Err(TurnEngineError::InvalidRequest(
                "stable_prefix_messages exceeds initial message count".to_string(),
            ));
        }
        if request.portability == ContextPortability::Portable
            && !request.delegated_state.is_empty()
        {
            return Err(TurnEngineError::InvalidRequest(
                "portable turns cannot begin with delegated provider state".to_string(),
            ));
        }
        Ok(())
    }

    fn finalize_tool_exchange(
        &self,
        state: &mut TurnState,
    ) -> Result<Vec<EngineToolResult>, PortError> {
        let Some(response) = state.pending_model_response.take() else {
            return Ok(Vec::new());
        };
        if response
            .tool_requests
            .as_ref()
            .is_none_or(|requests| requests.is_empty())
        {
            return Ok(Vec::new());
        }
        let results = response
            .tool_requests
            .iter()
            .flatten()
            .filter_map(|request| {
                state
                    .tool_results
                    .iter()
                    .find(|result| result.request_id == request.id)
                    .cloned()
            })
            .collect::<Vec<_>>();
        if results.len()
            != response
                .tool_requests
                .as_ref()
                .map_or(0, |requests| requests.len())
        {
            state.pending_model_response = Some(response);
            return Err(PortError::configuration(
                "tool exchange is incomplete and cannot be formatted",
            ));
        }
        let messages = match self
            .effects
            .conversation
            .format_tool_exchange(&response, &results)
        {
            Ok(messages) => messages,
            Err(error) => {
                state.pending_model_response = Some(response);
                return Err(error);
            }
        };
        state.messages.extend(messages);
        Ok(results)
    }

    async fn persist_policy_update(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        metadata: Value,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        state.policy_applied_for_iteration = true;
        let checkpoint = self.build_checkpoint(state, sequence, true);
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Policy_applied,
            Some(invocation_id),
            Some(state.iteration),
            json!({
                "messages": state.messages.clone(),
                "stablePrefixMessages": state.stable_prefix_messages,
                "metadata": metadata,
            }),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "host policy",
                request_id: invocation_id.to_string(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    async fn persist_tool_exchange(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        results: &[EngineToolResult],
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let mut sequence = state.sequence;
        let mut events = Vec::with_capacity(results.len() + 1);
        for result in results {
            sequence += 1;
            events.push(self.build_event(
                state,
                sequence,
                EngineEventKind::Tool_result_committed,
                Some(invocation_id),
                Some(state.iteration),
                json!({ "toolResult": result }),
            ));
        }
        sequence += 1;
        events.push(self.build_event(
            state,
            sequence,
            EngineEventKind::Conversation_updated,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "messageCount": state.messages.len() }),
        ));
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        events.push(checkpoint_event);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&events, &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "tool exchange",
                request_id: invocation_id.to_string(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = checkpoint.last_sequence as u64 + 1;
        Ok(checkpoint)
    }

    async fn persist_model_reconciliation_required(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let reconciliation = state
            .model_reconciliation
            .as_ref()
            .expect("model reconciliation state must exist before persistence");
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Model_reconciliation_required,
            Some(invocation_id),
            Some(state.iteration),
            serde_json::to_value(reconciliation).unwrap_or(Value::Null),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "model reconciliation",
                request_id: invocation_id.to_string(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    async fn persist_model_reconciliation(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        reconciliation: &ModelReconciliationState,
        response: &ModelInvocationResponse,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Model_invocation_reconciled,
            Some(invocation_id),
            Some(state.iteration),
            json!({
                "reconciliation": reconciliation,
                "hasOutput": response.output.is_some(),
                "toolRequests": response.tool_requests.as_ref().map_or(0, |requests| requests.len()),
                "metadata": response.metadata,
            }),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "model reconciliation resolution",
                request_id: invocation_id.to_string(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    async fn persist_model_response(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        response: &ModelInvocationResponse,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Model_invocation_completed,
            Some(invocation_id),
            Some(state.iteration),
            json!({
                "hasOutput": response.output.is_some(),
                "toolRequests": response.tool_requests.as_ref().map_or(0, |requests| requests.len()),
                "nextPortability": response.next_context_state.as_ref().map(|s| &s.portability),
                "delegatedState": response.next_context_state.as_ref().map(|s| &s.delegated_state),
                "metadata": response.metadata,
            }),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "model response",
                request_id: invocation_id.to_string(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    async fn execute_tool(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        request: &EngineToolRequest,
        cancellation: &CancellationToken,
    ) -> Result<EngineToolResult, ExecuteToolError> {
        self.emit(
            state,
            EngineEventKind::Permission_requested,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "toolRequest": request }),
        )
        .await
        .map_err(ExecuteToolError::Engine)?;
        let decision = self
            .effects
            .permission
            .authorize(request, cancellation)
            .await
            .map_err(ExecuteToolError::Permission)?;
        self.emit_permission_resolved(state, invocation_id, request, &decision)
            .await
            .map_err(ExecuteToolError::Engine)?;

        if !decision.approved {
            let error_kind = decision
                .metadata
                .get("errorKind")
                .and_then(Value::as_str)
                .unwrap_or("permission_denied")
                .to_string();
            return Ok(EngineToolResult {
                request_id: request.id.clone(),
                name: request.name.clone(),
                outcome: ToolOutcome::Failed,
                output: Some(Value::String(
                    decision
                        .reason
                        .unwrap_or_else(|| "Permission denied".to_string()),
                )),
                error_kind: Some(error_kind),
                metadata: decision.metadata,
            });
        }

        if cancellation.is_cancelled() {
            return Err(ExecuteToolError::Cancelled);
        }

        self.emit(
            state,
            EngineEventKind::Tool_execution_started,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "toolRequest": request }),
        )
        .await
        .map_err(ExecuteToolError::Engine)?;
        if cancellation.is_cancelled() {
            return Err(ExecuteToolError::Cancelled);
        }
        let result = match self.effects.tools.execute(request, cancellation).await {
            Ok(result) => result,
            Err(error) if error.configuration_error => {
                return Err(ExecuteToolError::Configuration(error));
            }
            Err(error) => EngineToolResult {
                request_id: request.id.clone(),
                name: request.name.clone(),
                outcome: if error.outcome_unknown {
                    ToolOutcome::Indeterminate
                } else {
                    ToolOutcome::Failed
                },
                output: Some(Value::String(if error.outcome_unknown {
                    format!(
                        "Tool '{}' outcome is unknown and requires reconciliation: {error}",
                        request.name
                    )
                } else {
                    format!("Tool '{}' failed: {error}", request.name)
                })),
                error_kind: Some(if error.outcome_unknown {
                    "effect_outcome_unknown".to_string()
                } else {
                    "tool_error".to_string()
                }),
                metadata: Value::Null,
            },
        };
        Ok(result)
    }

    async fn persist_tool_result(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        request: &EngineToolRequest,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let result = state
            .tool_results
            .last()
            .expect("tool result must be added before persistence");
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Tool_execution_completed,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "toolResult": result }),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "tool result",
                request_id: request.id.clone(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    async fn persist_reconciliation(
        &self,
        state: &mut TurnState,
        result: &EngineToolResult,
    ) -> Result<EngineCheckpoint, TurnEngineError> {
        let sequence = state.sequence + 1;
        let checkpoint = self.build_checkpoint(state, sequence, false);
        let invocation_id = state
            .active_invocation_id
            .as_deref()
            .unwrap_or("reconciliation");
        let event = self.build_event(
            state,
            sequence,
            EngineEventKind::Tool_result_reconciled,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "toolResult": result }),
        );
        let checkpoint_event = self.build_checkpoint_event(state, &checkpoint, invocation_id);
        if let Err(source) = self
            .effects
            .durability
            .append_with_checkpoint(&[event, checkpoint_event], &checkpoint)
            .await
        {
            return Err(TurnEngineError::RecoveryRequired {
                stage: "tool reconciliation",
                request_id: result.request_id.clone(),
                checkpoint: Box::new(checkpoint),
                tool_results: state.tool_results.clone(),
                source: Box::new(source),
            });
        }
        state.sequence = sequence + 1;
        Ok(checkpoint)
    }

    fn build_checkpoint_event(
        &self,
        state: &TurnState,
        checkpoint: &EngineCheckpoint,
        invocation_id: &str,
    ) -> EngineEvent {
        self.build_event(
            state,
            checkpoint.last_sequence as u64 + 1,
            EngineEventKind::Checkpoint_created,
            Some(invocation_id),
            Some(checkpoint.iteration as usize),
            json!({
                "checkpointId": checkpoint.id,
                "includedThroughSequence": checkpoint.last_sequence,
            }),
        )
    }

    fn build_checkpoint(
        &self,
        state: &TurnState,
        last_sequence: u64,
        resume_same_iteration: bool,
    ) -> EngineCheckpoint {
        EngineCheckpoint {
            id: self.effects.ids.next_id("checkpoint"),
            session_id: state.session_id.clone(),
            turn_id: state.turn_id.clone(),
            run_id: state.run_id.clone(),
            parent_run_id: state.parent_run_id.clone(),
            delegation_depth: state.delegation_depth,
            iteration: state.iteration as i32,
            last_sequence: last_sequence as i64,
            messages: state.messages.clone(),
            stable_prefix_messages: state.stable_prefix_messages as i32,
            inputs: if state.inputs.is_null() {
                None
            } else {
                Some(state.inputs.clone())
            },
            active_invocation_id: state.active_invocation_id.clone(),
            pending_tool_requests: Some(state.pending_tool_requests.clone()),
            completed_tool_results: Some(state.tool_results.clone()),
            completed_model_iterations: state.completed_model_iterations as i32,
            reconciliation_required: state.reconciliation_required
                || state
                    .tool_results
                    .last()
                    .is_some_and(|result| result.outcome == ToolOutcome::Indeterminate),
            model_reconciliation: state.model_reconciliation.clone(),
            pending_output: state.pending_output.clone(),
            final_output_ready: state.final_output_ready,
            pending_model_response: state.pending_model_response.clone(),
            resume_same_iteration,
            policy_applied_for_iteration: state.policy_applied_for_iteration,
            context_state: InvocationContextState {
                portability: state.portability,
                delegated_state: Some(state.delegated_state.clone()),
            },
            metadata: Value::Null,
        }
    }

    async fn emit_permission_resolved(
        &self,
        state: &mut TurnState,
        invocation_id: &str,
        request: &EngineToolRequest,
        decision: &EnginePermissionDecision,
    ) -> Result<(), TurnEngineError> {
        self.emit(
            state,
            EngineEventKind::Permission_resolved,
            Some(invocation_id),
            Some(state.iteration),
            json!({ "toolRequestId": request.id, "decision": decision }),
        )
        .await
    }

    // The terminal helpers below are reachable from dozens of early returns in
    // `run`. They return heap-allocated futures so each call site only holds a
    // pointer: in unoptimised builds every inline `async fn` call site reserves
    // its own stack slot for the callee's whole state machine, which made the
    // poll frame of `run` ~430 KiB and overflowed the 1 MiB Windows main thread.
    fn commit_success<'a>(
        &'a self,
        state: TurnState,
        cancellation: &'a CancellationToken,
    ) -> TurnFuture<'a> {
        Box::pin(self.commit(
            state,
            TurnStatus::Success,
            EngineEventKind::Turn_committed,
            cancellation,
        ))
    }

    fn apply_final_policy<'a>(
        &'a self,
        mut state: TurnState,
        cancellation: &'a CancellationToken,
    ) -> TurnFuture<'a> {
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return self.commit_cancelled(state, cancellation).await;
            }
            let request = FinalOutputPolicyRequest {
                session_id: state.session_id.clone(),
                turn_id: state.turn_id.clone(),
                iteration: state.iteration as i32,
                messages: state.messages.clone(),
                output: state.output.clone(),
                inputs: Some(state.inputs.clone()),
            };
            let result = match self
                .effects
                .policy
                .before_commit(request, cancellation)
                .await
            {
                Ok(result) => result,
                Err(error) => {
                    if cancellation.is_cancelled() {
                        return self.commit_cancelled(state, cancellation).await;
                    }
                    return self
                        .commit_failed(state, &error.error_kind, &error.message, cancellation)
                        .await;
                }
            };
            if cancellation.is_cancelled() {
                return self.commit_cancelled(state, cancellation).await;
            }
            state.output = result.output;
            self.commit_success(state, cancellation).await
        })
    }

    fn commit_cancelled<'a>(
        &'a self,
        state: TurnState,
        cancellation: &'a CancellationToken,
    ) -> TurnFuture<'a> {
        Box::pin(self.commit(
            state,
            TurnStatus::Cancelled,
            EngineEventKind::Turn_cancelled,
            cancellation,
        ))
    }

    fn commit_failed<'a>(
        &'a self,
        mut state: TurnState,
        error_kind: &str,
        message: &str,
        cancellation: &'a CancellationToken,
    ) -> TurnFuture<'a> {
        state.output = Some(json!({ "errorKind": error_kind, "message": message }));
        Box::pin(self.commit(
            state,
            TurnStatus::Failed,
            EngineEventKind::Turn_failed,
            cancellation,
        ))
    }

    fn commit_reconciliation<'a>(
        &'a self,
        mut state: TurnState,
        error_kind: &str,
        message: &str,
        cancellation: &'a CancellationToken,
    ) -> TurnFuture<'a> {
        state.output = Some(json!({ "errorKind": error_kind, "message": message }));
        Box::pin(self.commit(
            state,
            TurnStatus::Reconciliation_required,
            EngineEventKind::Turn_reconciliation_required,
            cancellation,
        ))
    }

    async fn commit(
        &self,
        mut state: TurnState,
        status: TurnStatus,
        kind: EngineEventKind,
        cancellation: &CancellationToken,
    ) -> Result<TurnEngineResult, TurnEngineError> {
        let iteration = state.iteration;
        let terminal_payload = json!({ "status": status, "output": state.output });
        self.emit(&mut state, kind, None, Some(iteration), terminal_payload)
            .await?;
        let mut commit = TurnCommit {
            session_id: state.session_id.clone(),
            turn_id: state.turn_id.clone(),
            status,
            output: state.output.clone(),
            messages: state.messages.clone(),
            iterations: state.completed_model_iterations as i32,
            last_sequence: state.sequence as i64,
            context_state: InvocationContextState {
                portability: state.portability,
                delegated_state: Some(state.delegated_state.clone()),
            },
            model_reconciliation: state.model_reconciliation.clone(),
        };

        let post_commit_error = if status == TurnStatus::Success {
            let effect_id = format!(
                "post_commit:{}:{}:{}:{}",
                commit.session_id.len(),
                commit.session_id,
                commit.turn_id.len(),
                commit.turn_id
            );
            let started = self
                .emit(
                    &mut state,
                    EngineEventKind::Post_commit_started,
                    None,
                    Some(iteration),
                    json!({ "effectId": effect_id }),
                )
                .await;
            if let Err(error) = started {
                Some(format!(
                    "post-commit effect '{effect_id}' was not started because its start event could not be persisted: {error}"
                ))
            } else {
                match self
                    .effects
                    .post_commit
                    .after_commit(&effect_id, &commit, cancellation)
                    .await
                {
                    Ok(()) => self
                        .emit(
                            &mut state,
                            EngineEventKind::Post_commit_completed,
                            None,
                            Some(iteration),
                            json!({ "effectId": effect_id }),
                        )
                        .await
                        .err()
                        .map(|error| {
                            format!(
                                "post-commit effect '{effect_id}' completed, but its completion event could not be persisted: {error}"
                            )
                        }),
                    Err(source) => {
                        let message = source.to_string();
                        let event_error = self
                            .emit(
                                &mut state,
                                EngineEventKind::Post_commit_failed,
                                None,
                                Some(iteration),
                                json!({ "effectId": effect_id, "message": message }),
                            )
                            .await
                            .err();
                        Some(match event_error {
                            Some(error) => format!(
                                "{message}; failure event for post-commit effect '{effect_id}' could not be persisted: {error}"
                            ),
                            None => message,
                        })
                    }
                }
            }
        } else {
            None
        };
        commit.last_sequence = state.sequence as i64;

        Ok(TurnEngineResult {
            commit,
            snapshots: state.snapshots,
            tool_results: state.tool_results,
            post_commit_error,
        })
    }

    async fn emit(
        &self,
        state: &mut TurnState,
        kind: EngineEventKind,
        invocation_id: Option<&str>,
        iteration: Option<usize>,
        payload: Value,
    ) -> Result<(), TurnEngineError> {
        let sequence = state.sequence + 1;
        let event = self.build_event(state, sequence, kind, invocation_id, iteration, payload);
        self.effects
            .durability
            .append(&event)
            .await
            .map_err(|source| TurnEngineError::Port {
                stage: "event journal",
                source,
            })?;
        state.sequence = sequence;
        Ok(())
    }

    fn build_event(
        &self,
        state: &TurnState,
        sequence: u64,
        kind: EngineEventKind,
        invocation_id: Option<&str>,
        iteration: Option<usize>,
        payload: Value,
    ) -> EngineEvent {
        EngineEvent {
            sequence: sequence as i64,
            id: self.effects.ids.next_id("event"),
            timestamp: self.effects.clock.now(),
            session_id: state.session_id.clone(),
            turn_id: state.turn_id.clone(),
            run_id: state.run_id.clone(),
            parent_run_id: state.parent_run_id.clone(),
            delegation_depth: state.delegation_depth,
            invocation_id: invocation_id.map(str::to_string),
            iteration: iteration.map(|value| value as i32),
            kind,
            payload: Some(payload),
        }
    }
}

enum ExecuteToolError {
    Cancelled,
    Permission(PortError),
    Configuration(PortError),
    Engine(TurnEngineError),
}

struct TurnState {
    session_id: String,
    turn_id: String,
    run_id: String,
    parent_run_id: Option<String>,
    delegation_depth: i32,
    messages: Vec<Message>,
    inputs: Value,
    max_iterations: usize,
    max_model_attempts: usize,
    stable_prefix_messages: usize,
    portability: ContextPortability,
    delegated_state: Vec<DelegatedStateReference>,
    active_invocation_id: Option<String>,
    pending_tool_requests: Vec<EngineToolRequest>,
    reconciliation_required: bool,
    model_reconciliation: Option<ModelReconciliationState>,
    completed_model_iterations: usize,
    pending_output: Option<Value>,
    final_output_ready: bool,
    pending_model_response: Option<ModelInvocationResponse>,
    policy_applied_for_iteration: bool,
    reconciliation_resolution: Option<EngineToolResult>,
    model_reconciliation_resolution: Option<ModelInvocationResponse>,
    iteration: usize,
    sequence: u64,
    output: Option<Value>,
    snapshots: Vec<super::ModelInvocationContextSnapshot>,
    tool_results: Vec<EngineToolResult>,
}

impl TurnState {
    fn new(request: TurnEngineRequest) -> Self {
        Self {
            session_id: request.session_id,
            turn_id: request.turn_id,
            run_id: request.run_id,
            parent_run_id: request.parent_run_id,
            delegation_depth: request.delegation_depth,
            messages: request.messages,
            inputs: request.inputs,
            max_iterations: request.max_iterations,
            max_model_attempts: request.max_model_attempts,
            stable_prefix_messages: request.stable_prefix_messages,
            portability: request.portability,
            delegated_state: request.delegated_state,
            active_invocation_id: request.active_invocation_id,
            pending_tool_requests: request.pending_tool_requests,
            iteration: request.start_iteration,
            sequence: request.initial_sequence,
            output: None,
            snapshots: Vec::new(),
            tool_results: request.completed_tool_results,
            reconciliation_required: request.reconciliation_required,
            model_reconciliation: request.model_reconciliation,
            completed_model_iterations: request.completed_model_iterations,
            pending_output: request.pending_output,
            final_output_ready: request.final_output_ready,
            pending_model_response: request.pending_model_response,
            policy_applied_for_iteration: request.policy_applied_for_iteration,
            reconciliation_resolution: request.reconciliation_resolution,
            model_reconciliation_resolution: request.model_reconciliation_resolution,
        }
    }

    fn apply_model_response(
        &mut self,
        invocation_id: &str,
        response: &ModelInvocationResponse,
    ) -> Result<(), String> {
        self.completed_model_iterations += 1;
        if response
            .tool_requests
            .as_ref()
            .is_none_or(|requests| requests.is_empty())
        {
            let assistant_messages = response.assistant_messages.clone().unwrap_or_default();
            if assistant_messages.is_empty() {
                // Providers that keep context provider-side may omit portable
                // assistant messages; the transcript still records the reply.
                if let Some(text) = response
                    .output
                    .as_ref()
                    .and_then(serde_json::Value::as_str)
                    .filter(|text| !text.is_empty())
                {
                    self.messages
                        .push(Message::with_text(crate::model::Role::Assistant, text));
                }
            } else {
                self.messages.extend(assistant_messages);
            }
            self.pending_model_response = None;
        } else {
            self.pending_model_response = Some(response.clone());
        }
        self.apply_provider_state(response)?;
        self.active_invocation_id = Some(invocation_id.to_string());
        self.pending_tool_requests = response.tool_requests.clone().unwrap_or_default();
        self.pending_output = response.output.clone();
        self.final_output_ready = self.pending_tool_requests.is_empty();
        Ok(())
    }

    fn apply_provider_state(&mut self, response: &ModelInvocationResponse) -> Result<(), String> {
        if let Some(next) = &response.next_context_state {
            self.portability = next.portability;
            self.delegated_state = next.delegated_state.clone().unwrap_or_default();
        } else if self.portability == ContextPortability::Portable {
            self.delegated_state.clear();
        }

        if self.portability == ContextPortability::Portable && !self.delegated_state.is_empty() {
            return Err("portable provider state cannot retain delegated references".to_string());
        }
        if self.portability == ContextPortability::Delegated && self.delegated_state.is_empty() {
            return Err("delegated provider state requires at least one reference".to_string());
        }
        Ok(())
    }
}
