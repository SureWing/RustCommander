//! Per-pane generation counters. Every async request carries the generation it was
//! issued with; stale answers (older generation) are dropped. This is the fix pattern
//! for the v0.2.x "slow DirLoaded overwrites newer listing" class of bugs, and should be
//! reused for search / quick-jump / folder-size workers.

use rc_core::PaneId;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PaneGenerations {
    left: u64,
    right: u64,
}

impl PaneGenerations {
    pub fn bump(&mut self, pane: PaneId) -> u64 {
        let slot = self.slot(pane);
        *slot = slot.wrapping_add(1);
        *slot
    }

    pub fn current(&self, pane: PaneId) -> u64 {
        match pane {
            PaneId::Left => self.left,
            PaneId::Right => self.right,
        }
    }

    pub fn is_current(&self, pane: PaneId, generation: u64) -> bool {
        self.current(pane) == generation
    }

    fn slot(&mut self, pane: PaneId) -> &mut u64 {
        match pane {
            PaneId::Left => &mut self.left,
            PaneId::Right => &mut self.right,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_generation_is_rejected() {
        let mut g = PaneGenerations::default();
        let first = g.bump(PaneId::Left);
        let second = g.bump(PaneId::Left);
        assert!(!g.is_current(PaneId::Left, first));
        assert!(g.is_current(PaneId::Left, second));
        assert_eq!(g.current(PaneId::Right), 0);
    }
}
