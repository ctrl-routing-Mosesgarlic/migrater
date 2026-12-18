//! The immutable bundle every stage of a run receives.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::config::{ExecutionPolicy, ResolvedConfig};
use crate::{MigrationObserver, NoopObserver, RunId};

/// Who ran what, where, and when.
#[derive(Debug, Clone)]
pub struct RunMetadata {
    pub run_id: RunId,
    pub tool_version: &'static str,
    pub started_at: SystemTime,
    /// The redacted target (R8); `None` for a run built without configuration.
    pub target: Option<crate::Target>,
}

impl Default for RunMetadata {
    fn default() -> Self {
        Self {
            run_id: RunId::generate(),
            tool_version: env!("CARGO_PKG_VERSION"),
            started_at: SystemTime::now(),
            target: None,
        }
    }
}

/// Set from a Ctrl-C handler; the engine stops at the next safe point.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Configuration, policy, metadata and observer, passed by reference to
/// every stage.
#[derive(Clone)]
pub struct RunContext {
    pub config: Option<Arc<ResolvedConfig>>,
    pub policy: ExecutionPolicy,
    pub metadata: RunMetadata,
    pub observer: Arc<dyn MigrationObserver>,
    pub cancel: CancelToken,
}

impl Default for RunContext {
    fn default() -> Self {
        Self {
            config: None,
            policy: ExecutionPolicy::default(),
            metadata: RunMetadata::default(),
            observer: Arc::new(NoopObserver),
            cancel: CancelToken::default(),
        }
    }
}

impl RunContext {
    /// A context for one resolved project.
    pub fn new(config: Arc<ResolvedConfig>) -> Self {
        let policy = ExecutionPolicy::from_config(&config);
        let metadata = RunMetadata {
            target: Some(crate::Target::of(&config)),
            ..RunMetadata::default()
        };
        Self {
            config: Some(config),
            policy,
            metadata,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_observer(mut self, observer: Arc<dyn MigrationObserver>) -> Self {
        self.observer = observer;
        self
    }

    #[must_use]
    pub fn with_policy(mut self, policy: ExecutionPolicy) -> Self {
        self.policy = policy;
        self
    }
}

impl std::fmt::Debug for RunContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunContext")
            .field("policy", &self.policy)
            .field("metadata", &self.metadata)
            .finish_non_exhaustive()
    }
}
