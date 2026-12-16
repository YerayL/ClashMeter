//! FlClash 0.9.6 writes cumulative usage in batches, even without a REST
//! controller. Only today's counters are needed. Never copy its history or
//! keep a transaction open between samples.
use super::{add, Database, Date, Result};
use crate::{
    capture::{clean_host, Sample, Status},
    Rows,
};
use std::path::Path;

const QUERY: &str = "SELECT direct, app, CASE WHEN host='' THEN domain ELSE host END,
    up, down FROM usage_records WHERE day=?1";

pub(crate) struct Usage {
    db: Database,
    day: u64,
    version: Option<i64>,
    previous: Rows,
}

impl Usage {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Database::connect(path, 1, 250)?; // SQLITE_OPEN_READONLY
        db.run("PRAGMA trusted_schema=OFF")?;
        Ok(Self {
            db,
            day: 0,
            version: None,
            previous: Rows::new(),
        })
    }

    pub fn poll(&mut self) -> Result<Sample> {
        self.read(Date::today())
    }

    fn read(&mut self, Date(y, m, d): Date) -> Result<Sample> {
        let day = u64::from(y) * 10000 + u64::from(m) * 100 + u64::from(d);
        let mut sample = Sample {
            status: Status::FlStats,
            live: Rows::new(),
            delta: Rows::new(),
            change: [0, 0],
        };
        let version = {
            let stmt = self.db.prepare("PRAGMA data_version")?;
            if !stmt.next()? {
                return Err("No data version".into());
            }
            unsafe { (self.db.api.sqlite3_column_int64)(stmt.stmt, 0) }
        };
        if self.version == Some(version) && self.day == day {
            return Ok(sample);
        }

        let mut now = Rows::new();
        let stmt = self.db.prepare(QUERY)?;
        stmt.number(1, day)?;
        while stmt.next()? {
            let number = |column| unsafe { (self.db.api.sqlite3_column_int64)(stmt.stmt, column) };
            let route = match number(0) {
                0 => "代理",
                1 => "直连",
                _ => "未知",
            };
            let app = stmt.string(1)?;
            let name = app.rsplit(['/', '\\']).next().unwrap_or_default().trim();
            let name = if name.is_empty() { "未识别" } else { name };
            let host = clean_host(&stmt.string(2)?);
            // FlClash's local usage table has no device or browser profile.
            // Attribute these increments to this PC only in this reader.
            let key = (
                route.into(),
                name.chars().take(260).collect(),
                host,
                "local".into(),
            );
            add(
                &mut now,
                key,
                [number(3).max(0) as u64, number(4).max(0) as u64],
            );
        }

        // The first snapshot is a baseline, including after a source switch.
        // Only a move to a new calendar day starts fresh counters from zero.
        if self.version.is_some() && day >= self.day {
            for (key, bytes) in &now {
                let before = if day == self.day {
                    self.previous.get(key).copied().unwrap_or_default()
                } else {
                    [0, 0]
                };
                if bytes[0] < before[0] || bytes[1] < before[1] || *bytes == before {
                    continue;
                }
                let delta = [bytes[0] - before[0], bytes[1] - before[1]];
                sample.delta.insert(key.clone(), delta);
                for (sum, v) in sample.change.iter_mut().zip(delta) {
                    *sum = sum.saturating_add(v);
                }
            }
        }
        self.previous = now;
        self.day = day;
        self.version = Some(version);
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_usage_is_read_only_and_incremental() {
        let root = std::env::temp_dir().join(format!("clashmeter-usage-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("usage.sqlite");
        assert!(Usage::open(&path).is_err() && !path.exists());
        let writer = Database::connect(&path, 6, 100).unwrap();
        writer
            .run("CREATE TABLE usage_records(day,app,domain,host,node,direct,up,down)")
            .unwrap();
        writer.run("INSERT INTO usage_records VALUES(20261231,'C:\\path\\test.exe','example.com','','a',0,30,50)").unwrap();
        let mut usage = Usage::open(&path).unwrap();
        assert!(usage.db.run("DELETE FROM usage_records").is_err());
        let today = Date(2026, 12, 31);
        assert!(usage.read(today).unwrap().delta.is_empty());
        writer
            .run("UPDATE usage_records SET up=40,down=75")
            .unwrap();
        writer
            .run("INSERT INTO usage_records VALUES(20261231,'test.exe','','example.com','b',0,3,4)")
            .unwrap();
        writer.run("INSERT INTO usage_records VALUES(20261231,'','','https://EXAMPLE.org/path?query','',1,6,8)").unwrap();
        let sample = usage.read(today).unwrap();
        assert_eq!(sample.change, [19, 37]);
        assert_eq!(
            sample.delta[&(
                "代理".into(),
                "test.exe".into(),
                "example.com".into(),
                "local".into()
            )],
            [13, 29]
        );
        assert_eq!(
            sample.delta[&(
                "直连".into(),
                "未识别".into(),
                "example.org".into(),
                "local".into()
            )],
            [6, 8]
        );
        assert!(usage.read(today).unwrap().delta.is_empty());
        writer.run("UPDATE usage_records SET up=1,down=1").unwrap();
        assert!(usage.read(today).unwrap().delta.is_empty());
        writer
            .run("INSERT INTO usage_records VALUES(20270101,'a.exe','test','','',0,2,3)")
            .unwrap();
        assert_eq!(usage.read(Date(2027, 1, 1)).unwrap().change, [2, 3]);
        drop(usage);
        drop(writer);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
