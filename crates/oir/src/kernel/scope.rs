//! Scope tree + cancellation (owner: OIR-16 / M1-T5, wave 2).
//!
//! Minimal M1 scope: a root owns a CancellationToken; children derive
//! child tokens so a parent cancel reaches every descendant while a
//! child cancel never reaches its parent or siblings (architecture §2.4).

use tokio_util::sync::CancellationToken;

/// A cancellation scope. The root token is the one handed to the model
/// stream and tool execution; child tokens are derived per operation.
#[derive(Debug, Clone)]
pub struct Scope {
    token: CancellationToken,
}

impl Scope {
    /// Create a root scope with a fresh token.
    pub fn root() -> Self {
        Self {
            token: CancellationToken::new(),
        }
    }

    /// Wrap an existing token as a scope.
    pub fn from_token(token: CancellationToken) -> Self {
        Self { token }
    }

    /// The scope token (hand to llm::stream_with / cancellation checks).
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// A token cancelled whenever this scope's token is cancelled.
    pub fn child_token(&self) -> CancellationToken {
        self.token.child_token()
    }

    /// A child scope chained to this scope.
    #[must_use]
    pub fn child(&self) -> Self {
        Self {
            token: self.child_token(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Cancel this scope (and, by propagation, every descendant).
    pub fn cancel(&self) {
        self.token.cancel();
    }
}

impl Default for Scope {
    fn default() -> Self {
        Self::root()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_parent_cancel_reaches_child() {
        let root = Scope::root();
        let child = root.child();
        let grandchild_token = child.child_token();
        assert!(!child.is_cancelled());
        root.cancel();
        assert!(child.is_cancelled(), "child sees parent cancel");
        assert!(
            grandchild_token.is_cancelled(),
            "grandchild sees parent cancel"
        );
    }

    #[test]
    fn scope_child_cancel_leaves_parent() {
        let root = Scope::root();
        let child = root.child();
        child.cancel();
        assert!(child.is_cancelled());
        assert!(!root.is_cancelled(), "parent unaffected by child cancel");
        let sibling = root.child();
        assert!(
            !sibling.is_cancelled(),
            "sibling unaffected by child cancel"
        );
    }
}
