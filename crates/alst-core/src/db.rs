//! SQLite open/create and the migration runner.

use crate::Result;
use rusqlite::Connection;
use std::path::Path;

/// Migrations in order. Never edit an applied one; add a new numbered file.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_core.sql")),
    (2, include_str!("../migrations/0002_reader.sql")),
    (3, include_str!("../migrations/0003_dict_rules_meta.sql")),
    (4, include_str!("../migrations/0004_token_cache.sql")),
    (5, include_str!("../migrations/0005_sync.sql")),
    (6, include_str!("../migrations/0006_packs.sql")),
    (7, include_str!("../migrations/0007_srs.sql")),
    (8, include_str!("../migrations/0008_practice.sql")),
    (9, include_str!("../migrations/0009_dict_order.sql")),
    (10, include_str!("../migrations/0010_dict_senses.sql")),
    (11, include_str!("../migrations/0011_reading_positions.sql")),
    (12, include_str!("../migrations/0012_word_indexes.sql")),
];

pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::Error::Invalid(e.to_string()))?;
    }
    init(Connection::open(path)?)
}

pub fn open_in_memory() -> Result<Connection> {
    init(Connection::open_in_memory()?)
}

fn init(mut conn: Connection) -> Result<Connection> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    migrate(&mut conn)?;
    // Take the write lock at the start of a transaction, where the timeout above applies. A transaction that reads first
    // and then writes fails at once if another connection (a dictionary import) has committed in between.
    conn.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (version, sql) in MIGRATIONS.iter().filter(|(v, _)| *v > current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_create_core_tables_and_are_idempotent() {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        for t in [
            "works", "parts", "concepts", "terms", "term_parents", "media", "extension_state",
            "ext_data", "settings", "events", "_changes", "local_settings", "local_peers",
            "local_dict_dicts", "local_dict_entries", "local_dict_meta", "local_token_cache", "local_sync_clock",
            "local_sync_pending", "dictionaries", "extension_packages", "packs", "deck_configs", "decks", "note_types", "notes", "cards", "note_media", "local_example_pool", "local_native_approvals", "local_recordings",
        ] {
            let n: i64 = conn
                .query_row("SELECT count(*) FROM sqlite_master WHERE name = ?1", [t], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1, "missing table {t}");
        }
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.last().unwrap().0);
    }

    #[test]
    fn saving_works_while_another_connection_writes() {
        let path = std::env::temp_dir().join(format!("alst-busy-{}.db", crate::store::new_id()));
        let mut store = crate::Store::open(&path).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                let mut other = open(&path).unwrap();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let tx = other.transaction().unwrap();
                    tx.execute("INSERT INTO local_dict_dicts (title, language, imported_at) VALUES ('d', 'es', 1)", []).unwrap();
                    tx.commit().unwrap();
                    // SQLite's lock is not fair: with no gap at all, the other side can wait for ever.
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            });
            let saved: Vec<_> = (0..25)
                .map(|i| store.save_term("es", "gato", "gato", 1, &crate::TermPatch { notes: Some(i.to_string()), ..Default::default() }).map(|_| ()))
                .collect();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(saved.iter().all(Result::is_ok), "{:?}", saved.iter().find(|r| r.is_err()));
        });
        std::fs::remove_file(&path).ok();
    }
}
