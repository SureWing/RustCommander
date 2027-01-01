//! Per-pane and per-worker generation counters. Every async request carries the
//! generation it was issued with; stale answers (older generation) are dropped.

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

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
    }

    fn slot(&mut self, pane: PaneId) -> &mut u64 {
        match pane {
            PaneId::Left => &mut self.left,
            PaneId::Right => &mut self.right,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkerGenerations {
    pub pane: PaneGenerations,
    pub search: u64,
    pub quick_jump: u64,
    pub folder_size: u64,
    pub props_measure: u64,
    pub archive: u64,
    pub toast_token: u64,
    pub next_job_id: u64,
}

impl WorkerGenerations {
    pub fn bump_search(&mut self) -> u64 {
        self.search = self.search.wrapping_add(1);
        self.search
    }

    pub fn bump_quick_jump(&mut self) -> u64 {
        self.quick_jump = self.quick_jump.wrapping_add(1);
        self.quick_jump
    }

    pub fn bump_folder_size(&mut self) -> u64 {
        self.folder_size = self.folder_size.wrapping_add(1);
        self.folder_size
    }

    pub fn bump_props_measure(&mut self) -> u64 {
        self.props_measure = self.props_measure.wrapping_add(1);
        self.props_measure
    }

    pub fn bump_archive(&mut self) -> u64 {
        self.archive = self.archive.wrapping_add(1);
        self.archive
    }

    pub fn bump_toast(&mut self) -> u64 {
        self.toast_token = self.toast_token.wrapping_add(1);
        self.toast_token
    }

    pub fn alloc_job_id(&mut self) -> u64 {
        self.next_job_id = self.next_job_id.wrapping_add(1);
        self.next_job_id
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

    #[test]
    fn swap_exchanges_pane_generations() {
        let mut g = PaneGenerations::default();
        let l = g.bump(PaneId::Left);
        let r = g.bump(PaneId::Right);
        let r2 = g.bump(PaneId::Right);
        g.swap();
        assert_eq!(g.current(PaneId::Left), r2);
        assert_eq!(g.current(PaneId::Right), l);
        assert!(!g.is_current(PaneId::Left, r));
    }
}
