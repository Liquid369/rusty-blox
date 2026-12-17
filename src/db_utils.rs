use rocksdb::{BlockBasedOptions, ColumnFamilyDescriptor, Options, WriteBatch, WriteOptions, DB};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub const IN_PROGRESS: &str = "in-progress";

/// addr_index table options, shared by the server and every read-write tool: RocksDB
/// builds each flushed or compacted SST (WAL replay at open included) with the
/// opener's options, so a tool without these writes filterless addr_index SSTs.
/// Cost: ~10 bits/key of table-reader memory outside the block cache (+8.6 MB mainnet).
pub fn addr_index_block_options(b: &mut BlockBasedOptions) {
    b.set_block_size(32 * 1024);
    // Whole-key: FixedPrefix(1) is useless for Get.
    b.set_bloom_filter(10.0, false);
    b.set_whole_key_filtering(true);
}

/// Read-write opener for tools: every CF the DB has, so recovery can run.
/// ponytail: only addr_index gets the server's table options and prefix extractor;
/// other CFs keep Options::default(), so `blocks` opens leveled, not universal.
pub fn open_tool_db<P: AsRef<std::path::Path>>(
    opts: &Options,
    path: P,
) -> Result<DB, rocksdb::Error> {
    let descs: Vec<_> = DB::list_cf(opts, &path)?
        .into_iter()
        .map(|name| {
            let mut o = Options::default();
            if name == "addr_index" {
                o.set_prefix_extractor(rocksdb::SliceTransform::create_fixed_prefix(1));
                let mut b = BlockBasedOptions::default();
                addr_index_block_options(&mut b);
                o.set_block_based_table_factory(&b);
            }
            ColumnFamilyDescriptor::new(name, o)
        })
        .collect();
    DB::open_cf_descriptors(opts, path, descs)
}

/// Build a `WriteOptions` configured for bulk-ingest writes.
///
/// During the INITIAL full reindex the entire database is reconstructible from
/// PIVX Core's `.blk` files + LevelDB block index, so the RocksDB WAL is pure
/// fsync overhead on the hot write path. Disabling it makes bulk writes land in
/// the memtable without a per-batch WAL append/sync.
///
/// SAFETY: only ever call this on the initial bulk-sync path. The live / RPC
/// catch-up path MUST keep the WAL (a crash there must be recoverable), so it
/// uses `WriteOptions::default()` (WAL on). After the bulk phase completes the
/// caller flushes all memtables to disk so a later crash starts from a durable
/// state even though no WAL was written.
///
/// This only changes durability/commit granularity; it does NOT change any
/// key/value bytes, so the resulting DB is byte-identical to a WAL-on sync.
pub fn bulk_write_options() -> WriteOptions {
    let mut wo = WriteOptions::new();
    wo.disable_wal(true);
    wo
}
pub const COMPLETED: &str = "completed";
pub const INCOMPLETE: &str = "incomplete";

pub fn load_processed_files_from_db(db: &DB) -> Result<HashMap<PathBuf, String>, String> {
    let cf = db
        .cf_handle("chain_metadata")
        .ok_or("Chain metadata column family not found.")?;
    let mut file_states = HashMap::new();

    for result in db.iterator_cf(&cf, rocksdb::IteratorMode::Start) {
        let (key, value) = result.map_err(|e| e.to_string())?;
        let key_path = PathBuf::from(String::from_utf8_lossy(&key).into_owned());
        let state = String::from_utf8(value.to_vec())
            .map_err(|e| format!("Error converting value to String: {e}"))?;
        file_states.insert(key_path, state);
    }

    Ok(file_states)
}

pub async fn save_file_as_in_progress(db: &DB, file_path: &PathBuf) -> Result<(), String> {
    save_file_state(db, file_path, IN_PROGRESS).await
}

pub async fn save_file_as_completed(db: &DB, file_path: &PathBuf) -> Result<(), String> {
    save_file_state(db, file_path, COMPLETED).await
}

pub async fn save_file_as_incomplete(db: &DB, file_path: &PathBuf) -> Result<(), String> {
    save_file_state(db, file_path, INCOMPLETE).await
}

async fn save_file_state(db: &DB, file_path: &PathBuf, state: &str) -> Result<(), String> {
    let cf = db
        .cf_handle("chain_metadata")
        .ok_or("Chain metadata column family not found.")?;
    let key = file_path_to_key(file_path);
    db.put_cf(&cf, key.as_bytes(), state.as_bytes())
        .map_err(|e| e.to_string())
}

fn file_path_to_key(file_path: &PathBuf) -> String {
    file_path.to_string_lossy().into_owned()
}

// RocksDB operations - standalone functions
pub async fn perform_rocksdb_put(
    db: Arc<DB>,
    cf_name: &str,
    key: Vec<u8>,
    value: Vec<u8>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cf_name = cf_name.to_string();
    tokio::task::spawn_blocking(move || {
        let cf = db.cf_handle(&cf_name).ok_or("Column family not found")?;
        db.put_cf(&cf, key, value)
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    })
    .await
    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
}

pub async fn perform_rocksdb_get(
    db: Arc<DB>,
    cf_name: &str,
    key: Vec<u8>,
) -> Result<Option<Vec<u8>>, Box<dyn std::error::Error + Send + Sync>> {
    let cf_name = cf_name.to_string();
    tokio::task::spawn_blocking(move || {
        let cf = db.cf_handle(&cf_name).ok_or("Column family not found")?;
        db.get_cf(&cf, key)
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    })
    .await
    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
}

pub async fn perform_rocksdb_del(
    db: Arc<DB>,
    cf_name: &str,
    key: Vec<u8>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cf_name = cf_name.to_string();
    tokio::task::spawn_blocking(move || {
        let cf = db.cf_handle(&cf_name).ok_or("Column family not found")?;
        db.delete_cf(&cf, key)
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    })
    .await
    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
}

// Non-column-family helper functions for API handlers
pub async fn db_get_blocking(db: Arc<DB>, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let key = key.to_vec();
    tokio::task::spawn_blocking(move || db.get(&key).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

pub async fn db_put_blocking(db: Arc<DB>, key: &[u8], value: &[u8]) -> Result<(), String> {
    let key = key.to_vec();
    let value = value.to_vec();
    tokio::task::spawn_blocking(move || db.put(&key, &value).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

pub async fn db_delete_blocking(db: Arc<DB>, key: &[u8]) -> Result<(), String> {
    let key = key.to_vec();
    tokio::task::spawn_blocking(move || db.delete(&key).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

/// Batch write multiple key-value pairs to a column family in a single atomic operation
///
/// `bulk` selects the durability mode: on the initial full-reindex path pass
/// `true` to disable the WAL (the DB is fully reconstructible, so the WAL is
/// pure fsync overhead); on the live/RPC catch-up path pass `false` so writes
/// remain WAL-recoverable. Either way the key/value bytes written are identical.
pub async fn batch_put_cf(
    db: Arc<DB>,
    cf_name: &str,
    batch_items: Vec<(Vec<u8>, Vec<u8>)>,
    bulk: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cf_name = cf_name.to_string();
    tokio::task::spawn_blocking(move || {
        let cf = db.cf_handle(&cf_name).ok_or("Column family not found")?;
        let mut batch = WriteBatch::default();
        for (key, value) in batch_items {
            batch.put_cf(&cf, key, value);
        }
        let result = if bulk {
            db.write_opt(batch, &bulk_write_options())
        } else {
            db.write(batch)
        };
        result.map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    })
    .await
    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
}

#[cfg(test)]
mod tool_db_tests {
    use super::*;

    #[test]
    fn tool_opener_writes_filtered_addr_index_ssts() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut o = Options::default();
        o.create_if_missing(true);
        o.create_missing_column_families(true);
        DB::open_cf(&o, temp.path(), ["addr_index", "chain_state"]).unwrap();

        let db = open_tool_db(&Options::default(), temp.path()).unwrap();
        let cf = db.cf_handle("addr_index").unwrap();
        db.put_cf(&cf, b"aD123", [0u8; 49]).unwrap();
        db.flush_cf(&cf).unwrap();
        let props = db
            .property_value_cf(&cf, "rocksdb.aggregated-table-properties")
            .unwrap()
            .unwrap();
        assert!(props.contains("filter block size="), "{props}");
        assert!(!props.contains("filter block size=0;"), "{props}");

        // The property tells them apart: a default-options flush has no filter.
        let plain = tempfile::TempDir::new().unwrap();
        let db = DB::open_cf(&o, plain.path(), ["addr_index"]).unwrap();
        let cf = db.cf_handle("addr_index").unwrap();
        db.put_cf(&cf, b"aD123", [0u8; 49]).unwrap();
        db.flush_cf(&cf).unwrap();
        let props = db
            .property_value_cf(&cf, "rocksdb.aggregated-table-properties")
            .unwrap()
            .unwrap();
        assert!(props.contains("filter block size=0;"), "{props}");
    }
}
