//! Toolin domain models, sessions, messages, and shared errors.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    #[error("device credential invalid or expired")]
    AuthInvalidToken,
    #[error("request authentication failed")]
    AuthTotpFailed,
    #[error("request repeated or outside the time window")]
    AuthReplay,
    #[error("pairing code expired")]
    PairTokenExpired,
    #[error("protocol or Codex version unsupported")]
    VersionUnsupported,
    #[error("path outside the allowed workspace")]
    WorkspaceOutOfBounds,
    #[error("file write not authorized")]
    WriteNotAuthorized,
    #[error("file exceeds the transfer limit")]
    FileTooLarge,
    #[error("file changed since its base version")]
    FileConflict,
    #[error("Codex is unavailable")]
    ExecUnavailable,
    #[error("confirmation expired or no longer pending")]
    ConfirmExpired,
    #[error("bridge unavailable")]
    BridgeDegraded,
    #[error("request limit exceeded")]
    RateLimited,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Idle,
    Running,
    WaitingConfirm,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub title: String,
    pub workspace_id: String,
    pub updated_at: u64,
    pub status: SessionStatus,
    pub unread: u32,
    pub cached: bool,
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    #[default]
    ConfirmEach,
    WorkspaceAutoIfEnabled,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    ShellCommand,
    FileWrite,
    Network,
    Other,
}

pub fn requires_confirmation(
    mode: ApprovalMode,
    kind: Operation,
    risk: Risk,
    enabled_workspace: Option<&str>,
    current_workspace: &str,
) -> bool {
    !matches!(
        (mode, kind, risk, enabled_workspace),
        (ApprovalMode::WorkspaceAutoIfEnabled, Operation::Other, Risk::Low, Some(id)) if id == current_workspace
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirmation {
    pub confirm_id: String,
    pub run_id: String,
    pub kind: Operation,
    pub title: String,
    pub detail: String,
    pub risk: Risk,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmationResponse {
    pub confirm_id: String,
    pub decision: Decision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub ts: u64,
}

#[derive(Default)]
pub struct ConfirmationQueue {
    pending: std::collections::HashMap<String, (String, Confirmation)>,
}

impl ConfirmationQueue {
    pub fn insert(&mut self, owner: &str, event: Confirmation, now: u64) -> Result<(), ErrorCode> {
        self.pending.retain(|_, (_, e)| e.expires_at > now);
        if event.expires_at <= now {
            return Err(ErrorCode::ConfirmExpired);
        }
        if self.pending.len() >= 128 || self.pending.contains_key(&event.confirm_id) {
            return Err(ErrorCode::RateLimited);
        }
        self.pending
            .insert(event.confirm_id.clone(), (owner.into(), event));
        Ok(())
    }

    pub fn resolve(&mut self, owner: &str, id: &str, now: u64) -> Result<Confirmation, ErrorCode> {
        self.pending.retain(|_, (_, event)| event.expires_at > now);
        match self.pending.get(id) {
            Some((expected, _)) if expected == owner => self
                .pending
                .remove(id)
                .map(|(_, event)| event)
                .ok_or(ErrorCode::ConfirmExpired),
            _ => Err(ErrorCode::ConfirmExpired),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> Confirmation {
        Confirmation {
            confirm_id: "c1".into(),
            run_id: "r1".into(),
            kind: Operation::FileWrite,
            title: "Write request".into(),
            detail: "README.md".into(),
            risk: Risk::High,
            expires_at: 200,
        }
    }

    #[test]
    fn approvals_are_expiring_single_use_and_owner_bound() {
        let mut queue = ConfirmationQueue::default();
        queue.insert("phone-a", event(), 1).unwrap();
        assert_eq!(
            queue.resolve("phone-b", "c1", 100),
            Err(ErrorCode::ConfirmExpired)
        );
        assert!(queue.resolve("phone-a", "c1", 100).is_ok());
        assert_eq!(
            queue.resolve("phone-a", "c1", 101),
            Err(ErrorCode::ConfirmExpired)
        );
        queue.insert("phone-a", event(), 150).unwrap();
        assert_eq!(
            queue.resolve("phone-a", "c1", 200),
            Err(ErrorCode::ConfirmExpired)
        );
    }

    #[test]
    fn high_risk_is_never_auto_approved() {
        assert!(requires_confirmation(
            ApprovalMode::WorkspaceAutoIfEnabled,
            Operation::Other,
            Risk::High,
            Some("a"),
            "a"
        ));
        assert!(requires_confirmation(
            ApprovalMode::WorkspaceAutoIfEnabled,
            Operation::FileWrite,
            Risk::Low,
            Some("a"),
            "a"
        ));
        assert!(requires_confirmation(
            ApprovalMode::WorkspaceAutoIfEnabled,
            Operation::Other,
            Risk::Low,
            Some("a"),
            "b"
        ));
        assert!(requires_confirmation(
            ApprovalMode::ConfirmEach,
            Operation::Other,
            Risk::Low,
            Some("a"),
            "a"
        ));
    }
}
