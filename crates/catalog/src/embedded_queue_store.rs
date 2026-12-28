//! Durable checkpoints for the embedded write queue. This storage layer is not yet wired into
//! catalog edits or shutdown, and must not be used as evidence that an image was synchronized.
//!
//! A caller must hold the catalog's exclusive lock, coordinate this checkpoint with its catalog
//! journal, and retain work until both the image write and sync baseline are durable. This file
//! alone cannot make those separate operations transactional.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::embedded_queue::{PendingEmbeddedWrites, WriteTicket};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 32 << 20;
const MAX_TICKETS: usize = 1_000_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Checkpoint {
    version: u32,
    next_generation: u64,
    tickets: Vec<WriteTicket>,
}

/// Load a queue checkpoint. Missing is not the same as corrupt: only a genuinely missing file
/// produces an empty queue. Symlinks, oversized files, unsupported versions and invalid tickets
/// are returned as errors so a subsequent save cannot silently erase pending work.
pub fn load(path: &Path) -> std::io::Result<PendingEmbeddedWrites> {
    let bytes = match crate::safe_file::read_no_follow_max(path, MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(PendingEmbeddedWrites::default()),
        Err(e) => return Err(e),
    };
    let checkpoint: Checkpoint = serde_json::from_slice(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if checkpoint.version != VERSION || checkpoint.tickets.len() > MAX_TICKETS {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "unsupported or oversized embedded write checkpoint"));
    }
    PendingEmbeddedWrites::from_checkpoint(checkpoint.next_generation, &checkpoint.tickets)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Persist a queue with the existing durable atomic-file helper. The caller must hold an
/// exclusive catalog lock. An existing corrupt checkpoint is never replaced; the error must be
/// surfaced to the user. A missing checkpoint is created. Completed tickets must only have been
/// removed after their corresponding image and catalog bookkeeping are durable.
pub fn save(path: &Path, queue: &PendingEmbeddedWrites) -> std::io::Result<()> {
    // Validate an existing checkpoint, including refusing symlinks, before replacing it.
    let _ = load(path)?;
    let (next_generation, tickets) = queue.checkpoint();
    if tickets.len() > MAX_TICKETS {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many pending embedded writes"));
    }
    let bytes = serde_json::to_vec(&Checkpoint { version: VERSION, next_generation, tickets }).map_err(std::io::Error::other)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "embedded write checkpoint is too large"));
    }
    crate::safe_file::write_atomic(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_survives_restart_and_keeps_generation_counter() {
        let dir = lcc_testkit::TempDir::new("embedded-queue-checkpoint");
        let path = dir.join("queue.json");
        let mut queue = load(&path).unwrap();
        let first = queue.enqueue(42).unwrap();
        assert!(queue.complete(first));
        let waiting = queue.enqueue(9).unwrap();
        save(&path, &queue).unwrap();
        let mut reopened = load(&path).unwrap();
        assert_eq!(reopened.ticket(9), Some(waiting));
        let next = reopened.enqueue(42).unwrap();
        assert_ne!(next.generation, first.generation);
        assert!(!reopened.complete(first));
    }

    #[test]
    fn corrupt_and_future_checkpoints_are_never_replaced() {
        let dir = lcc_testkit::TempDir::new("embedded-queue-corrupt");
        let path = dir.join("queue.json");
        for data in [b"{not-json".as_slice(), br#"{"version":2,"nextGeneration":0,"tickets":[]}"#] {
            std::fs::write(&path, data).unwrap();
            assert!(load(&path).is_err());
            assert!(save(&path, &PendingEmbeddedWrites::default()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), data);
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_without_modifying_target() {
        let dir = lcc_testkit::TempDir::new("embedded-queue-link");
        let path = dir.join("queue.json");
        let target = dir.join("target");
        std::fs::write(&target, b"original").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(load(&path).is_err());
        assert!(save(&path, &PendingEmbeddedWrites::default()).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
    }
}
