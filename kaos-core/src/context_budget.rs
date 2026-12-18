//! Shared context allocation. Archives are never shortened to fit a model;
//! only the recent conversation and working evidence sent on a call are.

/// A conservative fallback for hosts that do not advertise a context window.
pub const UNKNOWN_WINDOW_TOKENS: u64 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub window_tokens: u64,
    pub history_bytes: usize,
    pub working_bytes: usize,
}

impl Budget {
    /// Reserve space for instructions, tool schemas, the reply and the current
    /// request before allocating history. Two UTF-8 bytes per token is a
    /// conservative estimate, not a tokenizer or a promise about every input.
    pub fn for_model(window: Option<u64>, cached: bool, request_bytes: usize) -> Self {
        let window_tokens = window.filter(|n| *n > 0).unwrap_or(UNKNOWN_WINDOW_TOKENS);
        let reserve = (window_tokens / 2).min(8_192);
        let available = usize::try_from(window_tokens.saturating_sub(reserve))
            .unwrap_or(usize::MAX / 2)
            .saturating_mul(2)
            .saturating_sub(request_bytes);
        // Reserve enough evidence for cross-session recall. Live GLM trials
        // found the former 8/16 KiB caps cheap but too lossy on long histories.
        let history_cap = if cached { 32 * 1024 } else { 16 * 1024 };
        // Quantize allocations so a slightly longer question does not rewrite
        // every excerpt and invalidate an otherwise identical cache prefix.
        let history_bytes = rung((available / 3).min(history_cap));
        let working_bytes = available.saturating_sub(history_bytes).min(64 * 1024);
        Self {
            window_tokens,
            history_bytes,
            working_bytes,
        }
    }

    /// Operator settings are ceilings within the model allocation. They cannot
    /// silently turn an 8K-context model into a 64K-context model.
    pub fn configured(mut self, cached: bool) -> Self {
        let key = if cached {
            "KAOS_CHAT_ANCHOR_BYTES"
        } else {
            "KAOS_CHAT_WINDOW_BYTES"
        };
        if let Some(n) = crate::config::positive_number(key) {
            self.history_bytes = self.history_bytes.min(n as usize);
        }
        if let Some(n) = crate::config::positive_number("KAOS_AGENT_CONTEXT_BYTES") {
            self.working_bytes = self.working_bytes.min(n as usize);
        }
        self
    }
}

fn rung(bytes: usize) -> usize {
    if bytes == 0 {
        0
    } else {
        1usize << (usize::BITS - 1 - bytes.leading_zeros())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_requests_share_a_cacheable_history_allocation() {
        for cached in [false, true] {
            assert_eq!(
                Budget::for_model(None, cached, 10).history_bytes,
                Budget::for_model(None, cached, 100).history_bytes
            );
        }
    }

    #[test]
    fn small_models_and_large_requests_leave_less_room_for_history() {
        let small = Budget::for_model(Some(8_192), true, 1_000);
        let large = Budget::for_model(Some(200_000), true, 1_000);
        assert!(small.history_bytes < large.history_bytes);
        assert!(small.working_bytes < large.working_bytes);
        assert!(small.history_bytes + small.working_bytes + 1_000 <= 8_192);
        let full = Budget::for_model(Some(8_192), true, 20_000);
        assert_eq!((full.history_bytes, full.working_bytes), (0, 0));
    }

    #[test]
    fn giant_windows_do_not_create_giant_permanent_chat_prompts() {
        let budget = Budget::for_model(Some(1_000_000), true, 0);
        assert_eq!(budget.history_bytes, 32 * 1024);
        assert_eq!(budget.working_bytes, 64 * 1024);
        assert_eq!(
            Budget::for_model(Some(1_000_000), false, 0).history_bytes,
            16 * 1024
        );
        assert_eq!(
            Budget::for_model(None, true, 0).window_tokens,
            UNKNOWN_WINDOW_TOKENS
        );
    }
}
