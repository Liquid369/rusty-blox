//! One-shot rewrite of addr_index SSTs written before the bloom filter existed.
//! RocksDB only builds a filter when it writes a file, so old files keep reading a
//! full data block per absent-address Get until compaction happens to touch them.

use rocksdb::{BottommostLevelCompaction, CompactOptions, DB};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

/// Opt-in, default false: the testnet explorer runs the same binary on the same disk,
/// so a default-on rewrite would start on both at once after a deploy.
pub const ENABLED_KEY: &str = "rocksdb.addr_index_filter_rewrite";
/// chain_state: highest SST number live when the rewrite first ran (u64 LE). File
/// numbers only grow and survive level moves, so any addr_index file at or below it
/// is old, and none left means done. No progress state to get out of step.
const K_CUTOFF: &[u8] = b"addr_index_filter_rewrite_cutoff";
/// Let startup catch-up and the first requests settle before adding compaction I/O.
const START_DELAY: Duration = Duration::from_secs(120);
/// Compactions of one file before giving up: the C API drops CompactRange's Status,
/// so the file still being live is the only failure signal.
const MAX_TRIES: u32 = 3;

pub fn is_enabled() -> bool {
    crate::config::get_global_config()
        .get_bool(ENABLED_KEY)
        .unwrap_or(false)
}

/// Spawns the rewrite on a detached thread. compact_range blocks for the length of a
/// compaction; on a tokio blocking thread it would hold runtime shutdown on SIGTERM.
/// Exit mid-compaction skips RocksDB's orderly close; reopen recovers from the WAL,
/// the same as for the detached sync thread.
pub fn spawn(db: Arc<DB>) {
    let spawned = std::thread::Builder::new()
        .name("addr-index-rewrite".into())
        .spawn(move || {
            std::thread::sleep(START_DELAY);
            if let Err(e) = run(&db, true, crate::analytics_live::reenrich_in_progress) {
                error!(error = %e, "addr_index filter rewrite stopped; restart resumes it");
            }
        });
    if let Err(e) = spawned {
        error!(error = %e, "addr_index filter rewrite not started");
    }
}

/// "/000123.sst" -> 123
fn file_number(name: &str) -> Option<u64> {
    name.trim_start_matches('/')
        .strip_suffix(".sst")?
        .parse()
        .ok()
}

type OldFile = (u64, Option<Vec<u8>>, Option<Vec<u8>>);

/// Live addr_index files at or below the cutoff, lowest start key first.
fn old_files(db: &DB, cutoff: u64) -> Result<Vec<OldFile>, String> {
    let mut old: Vec<_> = db
        .live_files()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|f| f.column_family_name == "addr_index")
        .filter_map(|f| Some((file_number(&f.name)?, f.start_key, f.end_key)))
        .filter(|(n, _, _)| *n <= cutoff)
        .collect();
    old.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(old)
}

/// Compacts one old file's own key range at a time until none is left. Before each
/// compaction, sleeps as long as the previous one took (~50% duty on a disk shared
/// with pivxd and bitcoind), doubled when it ran 4x the one before. Tests pass
/// `throttle=false` and a constant `paused`: the re-enrich guard is process-global.
pub fn run(db: &Arc<DB>, throttle: bool, paused: fn() -> bool) -> Result<(), String> {
    let state = db
        .cf_handle("chain_state")
        .ok_or("chain_state CF missing")?;
    let cf = db.cf_handle("addr_index").ok_or("addr_index CF missing")?;
    // Checked every start, not only before the cutoff exists: an enrich or reindex
    // in progress rewrites addr_index anyway, and compaction beside it only contends.
    if !crate::chain_state::addr_index_ready(db) {
        warn!("addr_index not ready; filter rewrite skipped until next start");
        return Ok(());
    }
    let cutoff = match db.get_cf(&state, K_CUTOFF).map_err(|e| e.to_string())? {
        Some(v) => u64::from_le_bytes(v.as_slice().try_into().map_err(|_| "bad cutoff")?),
        None => {
            let max = db
                .live_files()
                .map_err(|e| e.to_string())?
                .iter()
                .filter_map(|f| file_number(&f.name))
                .max()
                .unwrap_or(0);
            db.put_cf(&state, K_CUTOFF, max.to_le_bytes())
                .map_err(|e| e.to_string())?;
            max
        }
    };

    let mut opts = CompactOptions::default();
    // The default (IfHaveCompactionFilter) skips files already at the bottom level,
    // which is where nearly all old addr_index data sits. Plain Force, not
    // ForceOptimized: the 10.4 picker for the latter can skip an old input.
    opts.set_bottommost_level_compaction(BottommostLevelCompaction::Force);
    // Pinned (already the 10.4 default): exclusive would pause automatic compaction
    // for each call and let L0 pile up on a live server.
    opts.set_exclusive_manual_compaction(false);

    info!(
        cutoff,
        old = old_files(db, cutoff)?.len(),
        "addr_index filter rewrite starting"
    );
    let mut owed = Duration::ZERO;
    let mut prev = Duration::ZERO;
    let (mut last, mut tries) = (0u64, 0u32);
    let mut done = 0usize;
    loop {
        if throttle {
            std::thread::sleep(owed);
        }
        // A re-enrich can start after the one-time readiness check. Compaction beside
        // it is safe, only contended I/O; the cutoff persists, so the next start resumes.
        if paused() {
            warn!("re-enrich running; addr_index filter rewrite paused until next start");
            return Ok(());
        }
        let old = old_files(db, cutoff)?;
        let Some((num, start, end)) = old.into_iter().next() else {
            break;
        };
        tries = if num == last { tries + 1 } else { 1 };
        if tries > MAX_TRIES {
            return Err(format!(
                "SST {num} still live after {MAX_TRIES} compactions"
            ));
        }
        last = num;
        // An old L0 file usually spans most of the keyspace, so the first compaction
        // can cascade through nearly the whole CF (1.1-1.4 GB in 4-7 s on a mainnet
        // copy). Cost: a single compaction is not throttled; only the gaps between are.
        let t = Instant::now();
        db.compact_range_cf_opt(&cf, start.as_deref(), end.as_deref(), &opts);
        let took = t.elapsed();
        done += 1;
        info!(
            file = num,
            ms = took.as_millis() as u64,
            "addr_index old SST compaction returned"
        );
        let factor = if !prev.is_zero() && took > prev * 4 {
            2
        } else {
            1
        };
        owed = took * factor;
        prev = took;
    }
    info!(compactions = done, "addr_index filter rewrite done");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocksdb::Options;

    #[test]
    fn parses_sst_names() {
        assert_eq!(file_number("/000123.sst"), Some(123));
        assert_eq!(file_number("000007.sst"), Some(7));
        assert_eq!(file_number("/MANIFEST-000005"), None);
    }

    #[test]
    fn rewrites_old_files_once_and_only_when_ready() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut o = Options::default();
        o.create_if_missing(true);
        o.create_missing_column_families(true);
        let db = Arc::new(DB::open_cf(&o, temp.path(), ["chain_state", "addr_index"]).unwrap());
        let state = db.cf_handle("chain_state").unwrap();
        let cf = db.cf_handle("addr_index").unwrap();
        let key = |i: u32| [b"a".as_slice(), &i.to_be_bytes()].concat();
        for batch in 0..3u32 {
            for i in batch * 1000..(batch + 1) * 1000 {
                db.put_cf(&cf, key(i), [0u8; 49]).unwrap();
            }
            db.flush_cf(&cf).unwrap();
        }

        // Not ready (mid-enrich): no cutoff, nothing compacted.
        run(&db, false, || false).unwrap();
        assert!(db.get_cf(&state, K_CUTOFF).unwrap().is_none());

        db.put_cf(&state, b"address_index_complete", [1u8]).unwrap();
        db.put_cf(
            &state,
            crate::chain_state::ADDR_INDEX_VERSION_KEY,
            crate::parser::ADDR_INDEX_FORMAT_VERSION.to_le_bytes(),
        )
        .unwrap();

        // Paused: cutoff persists, files stay old for the next start.
        run(&db, false, || true).unwrap();
        let cut = u64::from_le_bytes(
            db.get_cf(&state, K_CUTOFF)
                .unwrap()
                .unwrap()
                .try_into()
                .unwrap(),
        );
        assert_eq!(old_files(&db, cut).unwrap().len(), 3);

        // Not ready again with the cutoff saved: still skipped.
        db.delete_cf(&state, b"address_index_complete").unwrap();
        run(&db, false, || false).unwrap();
        assert_eq!(old_files(&db, cut).unwrap().len(), 3);
        db.put_cf(&state, b"address_index_complete", [1u8]).unwrap();

        run(&db, false, || false).unwrap();
        assert!(old_files(&db, cut).unwrap().is_empty());
        assert_eq!(db.get_cf(&cf, key(2500)).unwrap().unwrap().len(), 49);

        // Later flushes get higher numbers: a rerun has nothing to do.
        db.put_cf(&cf, key(9), [1u8; 49]).unwrap();
        db.flush_cf(&cf).unwrap();
        run(&db, false, || false).unwrap();
        assert!(old_files(&db, cut).unwrap().is_empty());
    }
}
