use crate::application::ports::*;
use crate::domain::Envelope;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct SqliteStore {
    conn: Mutex<Connection>,
    cache_dir: PathBuf,
}

impl SqliteStore {
    pub fn open(path: &Path, cache_dir: PathBuf) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS outbox(
                message_id TEXT PRIMARY KEY, payload TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending',
                retry_count INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS processed_commands(
                command_id TEXT PRIMARY KEY, command_type TEXT NOT NULL,
                result TEXT NOT NULL, received_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS jobs(
                job_id TEXT PRIMARY KEY, attempt_id INTEGER, fencing_token INTEGER,
                pid INTEGER, status TEXT, epoch INTEGER, step INTEGER, checkpoint_sha TEXT);
             CREATE TABLE IF NOT EXISTS artifacts(
                sha256 TEXT PRIMARY KEY, kind TEXT, job_id TEXT, size INTEGER,
                origin TEXT, pinned INTEGER, created_at INTEGER, last_used INTEGER);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
            cache_dir,
        })
    }

    fn remove_dir(&self, sha: &str) {
        let dir = self.cache_dir.join(sha);
        super::filesystem::clear_readonly_tree(&dir);
        let _ = std::fs::remove_dir_all(dir);
    }
}

impl StorePort for SqliteStore {
    fn outbox_push(&self, env: &Envelope) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT OR IGNORE INTO outbox(message_id,payload,status,retry_count,created_at)
             VALUES(?1,?2,'pending',0,?3)",
            params![env.message_id, serde_json::to_string(env)?, now_ms()],
        )?;
        Ok(())
    }

    fn outbox_pending(&self) -> Result<Vec<Envelope>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT payload FROM outbox WHERE status='pending' ORDER BY created_at LIMIT 500",
        )?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        let mut v = Vec::new();
        for r in rows {
            let s = r?;
            if let Ok(e) = serde_json::from_str::<Envelope>(&s) {
                v.push(e);
            }
        }
        Ok(v)
    }

    fn outbox_ack(&self, message_id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "UPDATE outbox SET status='acked' WHERE message_id=?1",
            params![message_id],
        )?;
        Ok(())
    }

    fn outbox_purge(&self, older_than_secs: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "DELETE FROM outbox WHERE status='acked' AND created_at < ?1",
            params![now_ms() - older_than_secs * 1000],
        )?;
        Ok(())
    }

    fn command_result(&self, command_id: &str) -> Result<Option<String>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(
            "SELECT result FROM processed_commands WHERE command_id=?1",
            params![command_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
    }

    fn command_record(&self, command_id: &str, ctype: &str, result: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT OR REPLACE INTO processed_commands(command_id,command_type,result,received_at)
             VALUES(?1,?2,?3,?4)",
            params![command_id, ctype, result, now_ms()],
        )?;
        Ok(())
    }

    fn commands_purge(&self, older_than_secs: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "DELETE FROM processed_commands WHERE received_at < ?1",
            params![now_ms() - older_than_secs * 1000],
        )?;
        Ok(())
    }

    fn job_save(&self, r: &JobRecord) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT OR REPLACE INTO jobs(job_id,attempt_id,fencing_token,pid,status,epoch,step,checkpoint_sha)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                r.job_id,
                r.attempt_id,
                r.fencing_token,
                r.pid.map(|p| p as i64),
                r.status,
                r.epoch,
                r.step,
                r.checkpoint_sha
            ],
        )?;
        Ok(())
    }

    fn job_remove(&self, job_id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM jobs WHERE job_id=?1", params![job_id])?;
        Ok(())
    }

    fn jobs_all(&self) -> Result<Vec<JobRecord>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT job_id,attempt_id,fencing_token,pid,status,epoch,step,checkpoint_sha FROM jobs",
        )?;
        let rows = st.query_map([], |r| {
            Ok(JobRecord {
                job_id: r.get(0)?,
                attempt_id: r.get(1)?,
                fencing_token: r.get(2)?,
                pid: r.get::<_, Option<i64>>(3)?.map(|p| p as u32),
                status: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                epoch: r.get::<_, Option<i32>>(5)?.unwrap_or(0),
                step: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                checkpoint_sha: r.get(7)?,
            })
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }

    fn artifact_path(&self, sha: &str) -> Result<Option<PathBuf>> {
        let exists = {
            let c = self.conn.lock().unwrap();
            c.query_row(
                "SELECT 1 FROM artifacts WHERE sha256=?1",
                params![sha],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false)
        };
        let p = self.cache_dir.join(sha).join("data");
        Ok(if exists && p.exists() { Some(p) } else { None })
    }

    fn artifact_register(&self, a: &ArtifactRow) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let now = now_ms();
        c.execute(
            "INSERT OR REPLACE INTO artifacts(sha256,kind,job_id,size,origin,pinned,created_at,last_used)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?7)",
            params![
                a.sha256,
                a.kind,
                a.job_id,
                a.size as i64,
                a.origin,
                a.pinned as i64,
                now
            ],
        )?;
        Ok(())
    }

    fn artifact_touch(&self, sha: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "UPDATE artifacts SET last_used=?2 WHERE sha256=?1",
            params![sha, now_ms()],
        )?;
        Ok(())
    }

    fn artifact_pin(&self, sha: &str, pinned: bool) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "UPDATE artifacts SET pinned=?2 WHERE sha256=?1 AND origin='cached'",
            params![sha, pinned as i64],
        )?;
        Ok(())
    }

    fn artifacts_list(&self) -> Result<Vec<ArtifactRow>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT sha256,kind,job_id,size,origin,pinned FROM artifacts ORDER BY created_at",
        )?;
        let rows = st.query_map([], |r| {
            Ok(ArtifactRow {
                sha256: r.get(0)?,
                kind: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                job_id: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                size: r.get::<_, i64>(3)? as u64,
                origin: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                pinned: r.get::<_, i64>(5)? != 0,
            })
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }

    fn artifacts_total_size(&self) -> Result<u64> {
        let c = self.conn.lock().unwrap();
        let n: i64 = c.query_row("SELECT COALESCE(SUM(size),0) FROM artifacts", [], |r| {
            r.get(0)
        })?;
        Ok(n as u64)
    }

    fn evict(&self, need_bytes: u64, max_bytes: u64) -> Result<()> {
        let mut removed: Vec<String> = Vec::new();
        {
            let c = self.conn.lock().unwrap();
            let mut total: i64 =
                c.query_row("SELECT COALESCE(SUM(size),0) FROM artifacts", [], |r| {
                    r.get(0)
                })?;
            let cands: Vec<(String, i64)> = {
                let mut st = c.prepare(
                    "SELECT sha256,size FROM artifacts WHERE origin='cached' AND pinned=0 ORDER BY last_used ASC",
                )?;
                let it = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
                it.collect::<std::result::Result<Vec<_>, _>>()?
            };
            for (sha, size) in cands {
                if (total as u64).saturating_add(need_bytes) <= max_bytes {
                    break;
                }
                c.execute("DELETE FROM artifacts WHERE sha256=?1", params![sha])?;
                total -= size;
                removed.push(sha);
            }
        }
        for sha in removed {
            self.remove_dir(&sha);
        }
        Ok(())
    }

    fn prune_checkpoints(&self, job_id: &str, keep: usize) -> Result<()> {
        let mut removed: Vec<String> = Vec::new();
        {
            let c = self.conn.lock().unwrap();
            let old: Vec<String> = {
                let mut st = c.prepare(
                    "SELECT sha256 FROM artifacts WHERE job_id=?1 AND kind='checkpoint'
                     ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?2",
                )?;
                let it = st.query_map(params![job_id, keep as i64], |r| r.get::<_, String>(0))?;
                it.collect::<std::result::Result<Vec<_>, _>>()?
            };
            for sha in old {
                c.execute("DELETE FROM artifacts WHERE sha256=?1", params![sha])?;
                removed.push(sha);
            }
        }
        for sha in removed {
            self.remove_dir(&sha);
        }
        Ok(())
    }
}
