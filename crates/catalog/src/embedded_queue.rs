//! Generation-aware bookkeeping for deferred embedded-metadata writes.
//!
//! This is an in-memory building block, not a persistent queue or a file writer. The caller
//! must journal its state and coordinate writes before exposing lazy synchronization.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A write ticket identifies the exact edit generation a worker is about to process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WriteTicket {
    pub photo_id: u64,
    pub generation: u64,
}

/// A deduplicated queue. Each edit gets a new monotonically increasing generation, including
/// edits to a photo that was already waiting. A failed or stale write never removes newer work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingEmbeddedWrites {
    next_generation: u64,
    pending: BTreeMap<u64, u64>,
}

impl PendingEmbeddedWrites {
    /// Enqueue or re-enqueue a photo. If the counter is exhausted, no state is changed; callers
    /// must stop and retain the existing queue rather than reuse a live ticket.
    pub fn enqueue(&mut self, photo_id: u64) -> Result<WriteTicket, &'static str> {
        let generation = self.next_generation.checked_add(1).ok_or("embedded write generation exhausted")?;
        self.next_generation = generation;
        self.pending.insert(photo_id, generation);
        Ok(WriteTicket { photo_id, generation })
    }

    /// Capture the current generation for a worker. A missing photo has no pending work.
    pub fn ticket(&self, photo_id: u64) -> Option<WriteTicket> {
        self.pending.get(&photo_id).copied().map(|generation| WriteTicket { photo_id, generation })
    }

    /// Whether a worker's ticket still describes the latest queued edit. Recheck immediately
    /// before publication, with the catalog protected against concurrent edits. This check alone
    /// does not make the filesystem replacement or baseline update atomic.
    pub fn is_current(&self, ticket: WriteTicket) -> bool {
        self.pending.get(&ticket.photo_id) == Some(&ticket.generation)
    }

    /// Export state for a future journal. Both the counter and tickets must be saved together:
    /// reconstructing the counter from only pending tickets would permit a stale ticket to be
    /// reused after all items have completed.
    pub fn checkpoint(&self) -> (u64, Vec<WriteTicket>) {
        (self.next_generation, self.pending.iter().map(|(&photo_id, &generation)| WriteTicket { photo_id, generation }).collect())
    }

    /// Rebuild a queue from a previously saved checkpoint. Reject malformed records rather than
    /// silently discard pending changes or reuse a generation. This does not persist anything.
    pub fn from_checkpoint(next_generation: u64, tickets: &[WriteTicket]) -> Result<Self, &'static str> {
        let mut pending = BTreeMap::new();
        let mut generations = std::collections::BTreeSet::new();
        for &ticket in tickets {
            if ticket.generation == 0 || ticket.generation > next_generation {
                return Err("invalid embedded write generation");
            }
            if !generations.insert(ticket.generation) || pending.insert(ticket.photo_id, ticket.generation).is_some() {
                return Err("duplicate embedded write ticket");
            }
        }
        Ok(Self { next_generation, pending })
    }

    /// Called only after a verified write and durable baseline recording. Returns true only if
    /// the generation just written was still current and was removed from the queue.
    pub fn complete(&mut self, ticket: WriteTicket) -> bool {
        if !self.is_current(ticket) {
            return false;
        }
        self.pending.remove(&ticket.photo_id);
        true
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_edits_but_a_stale_completion_cannot_drop_a_new_edit() {
        let mut q = PendingEmbeddedWrites::default();
        let old = q.enqueue(10).unwrap();
        let new = q.enqueue(10).unwrap();
        let other = q.enqueue(11).unwrap();
        assert_eq!(q.len(), 2);
        assert!(!q.complete(old));
        assert_eq!(q.ticket(10), Some(new));
        assert!(q.complete(other));
        assert_eq!(q.ticket(10), Some(new));
        assert!(q.complete(new));
        assert!(q.is_empty());
    }

    #[test]
    fn old_ticket_cannot_complete_a_later_requeued_photo() {
        let mut q = PendingEmbeddedWrites::default();
        let first = q.enqueue(5).unwrap();
        assert!(q.complete(first));
        let later = q.enqueue(5).unwrap();
        assert_ne!(first, later);
        assert!(!q.complete(first));
        assert_eq!(q.ticket(5), Some(later));
    }

    #[test]
    fn checkpoint_keeps_generation_across_reopen_and_requeue() {
        let mut q = PendingEmbeddedWrites::default();
        let old = q.enqueue(5).unwrap();
        assert!(q.complete(old));
        let (counter, saved) = q.checkpoint();
        let mut reopened = PendingEmbeddedWrites::from_checkpoint(counter, &saved).unwrap();
        let later = reopened.enqueue(5).unwrap();
        assert!(!reopened.is_current(old));
        assert_ne!(old, later);
        assert!(reopened.is_current(later));
    }

    #[test]
    fn malformed_checkpoints_are_rejected_without_losing_work() {
        let t = WriteTicket { photo_id: 1, generation: 2 };
        assert!(PendingEmbeddedWrites::from_checkpoint(1, &[t]).is_err());
        assert!(PendingEmbeddedWrites::from_checkpoint(2, &[WriteTicket { photo_id: 1, generation: 0 }]).is_err());
        assert!(PendingEmbeddedWrites::from_checkpoint(2, &[t, t]).is_err());
        assert!(PendingEmbeddedWrites::from_checkpoint(2, &[t, WriteTicket { photo_id: 2, generation: 2 }]).is_err());
        assert!(PendingEmbeddedWrites::from_checkpoint(3, &[t, WriteTicket { photo_id: 1, generation: 3 }]).is_err());
        let restored = PendingEmbeddedWrites::from_checkpoint(2, &[t]).unwrap();
        assert_eq!(restored.ticket(1), Some(t));
    }

    #[test]
    fn exhausted_counter_preserves_pending_work() {
        let mut q = PendingEmbeddedWrites { next_generation: u64::MAX, pending: BTreeMap::from([(7, u64::MAX)]) };
        let before = q.clone();
        assert!(q.enqueue(7).is_err());
        assert_eq!(q, before);
        assert!(q.enqueue(8).is_err());
        assert_eq!(q, before);
    }
}
