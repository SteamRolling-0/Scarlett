//! Contracts for independently implemented game compatibility-layer adapters.

use scarlett_core::Capability;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeIdentity {
    pub id: String,
    pub display_name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityStatus {
    Supported,
    Experimental,
    Unavailable,
    Unverified,
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("runtime does not expose capability: {0:?}")]
    Unsupported(Capability),
    #[error("runtime operation failed: {0}")]
    Operation(String),
}

/// Implemented by a host-specific adapter. No concrete runtime is assumed here.
pub trait RuntimeAdapter {
    fn identity(&self) -> &RuntimeIdentity;
    fn capability_status(&self, capability: Capability) -> CapabilityStatus;
}
