//! Transactional library snapshots. Newest-first vectors use ascending slots from the oldest entry.
use super::{Entry, Paths, store};
use rusqlite::{Connection, TransactionBehavior};
use std::{
    fs,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Database(Arc<Mutex<Writer>>);

struct Writer {
    db: Connection,
    data_version: i64,
    saved: u64,
}

fn write(
    tx: &rusqlite::Transaction<'_>,
    entries: &[Entry],
) -> Result<(), Box<dyn std::error::Error>> {
    tx.execute(
        "DELETE FROM tracks WHERE slot >= ?1",
        [entries.len() as i64],
    )?;
    let mut upsert = tx.prepare(
        "INSERT INTO tracks(slot, entry) VALUES (?1, ?2)
         ON CONFLICT(slot) DO UPDATE SET entry=excluded.entry WHERE entry<>excluded.entry",
    )?;
    for (slot, entry) in entries.iter().rev().enumerate() {
        upsert.execute(rusqlite::params![
            slot as i64,
            serde_json::to_string(entry)?
        ])?;
    }
    Ok(())
}

pub fn load(paths: &Paths) -> Result<(Database, Vec<Entry>), String> {
    store::with_lock(paths, || open(paths).map_err(|e| e.to_string()))
}

fn open(paths: &Paths) -> Result<(Database, Vec<Entry>), Box<dyn std::error::Error>> {
    let mut db = Connection::open(paths.root.join("library.sqlite3"))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == 0 {
        tx.execute_batch(
            "CREATE TABLE tracks(slot INTEGER PRIMARY KEY, entry TEXT NOT NULL);
                          PRAGMA user_version=1;",
        )?;
        let old = paths.history();
        if old.try_exists()? {
            let text = fs::read_to_string(&old)?;
            match serde_json::from_str::<Vec<Entry>>(&text) {
                Ok(entries) => write(&tx, &entries)?,
                Err(_) => store::backup_corrupt(&old),
            }
        }
    } else if version != 1 {
        return Err("Unsupported library database version".into());
    }
    let data_version = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
    let mut entries = Vec::new();
    {
        let mut stmt = tx.prepare("SELECT entry FROM tracks ORDER BY slot DESC")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            entries.push(serde_json::from_slice(row.get_ref(0)?.as_bytes()?)?);
        }
    }
    tx.commit()?;
    Ok((
        Database(Arc::new(Mutex::new(Writer {
            db,
            data_version,
            saved: 0,
        }))),
        entries,
    ))
}

impl Database {
    pub fn save(&self, revision: u64, entries: &[Entry]) -> Result<(), String> {
        let mut writer = self.0.lock().map_err(|_| "Library writer is unavailable")?;
        if revision <= writer.saved {
            return Ok(());
        }
        let expected = writer.data_version;
        let tx = writer
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let actual: i64 = tx
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if expected != actual {
            return Err(
                "Another window changed the library. Reopen Flacora before editing again.".into(),
            );
        }
        write(&tx, entries).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        writer.saved = revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_keeps_all_entries_and_never_resurrects_cleared_history() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths {
            root: temp.path().into(),
        };
        let entries: Vec<_> = (0..1201)
            .map(|i| Entry {
                title: format!("Track {i}"),
                ..Default::default()
            })
            .collect();
        let old = serde_json::to_vec(&entries).unwrap();
        fs::write(paths.history(), &old).unwrap();
        let (db, loaded) = load(&paths).unwrap();
        assert_eq!(loaded, entries);
        db.save(2, &entries[1..]).unwrap();
        db.save(1, &entries).unwrap();
        assert_eq!(load(&paths).unwrap().1, entries[1..]);
        db.save(3, &[]).unwrap();
        assert!(load(&paths).unwrap().1.is_empty());
        assert_eq!(fs::read(paths.history()).unwrap(), old);
    }

    #[test]
    fn stale_windows_cannot_replace_new_data() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths {
            root: temp.path().into(),
        };
        let (db, _) = load(&paths).unwrap();
        let (second, _) = load(&paths).unwrap();
        db.save(1, &[Entry::default()]).unwrap();
        assert!(second.save(1, &[]).is_err());
        assert_eq!(load(&paths).unwrap().1.len(), 1);
    }
}
