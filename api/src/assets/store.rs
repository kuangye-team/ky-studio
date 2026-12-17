use super::service::{Filter, public};
use crate::{
    data::*,
    error::{Error, Result},
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as SqlValue};

pub fn insert(db: &Connection, v: &Value) -> Result<()> {
    db.execute(
        "INSERT INTO assets(id, name, filename, kind, origin, mime, size, created_at, job_id)
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            json_str(&v["id"]),
            json_str(&v["name"]),
            json_str(&v["filename"]),
            json_str(&v["kind"]),
            json_str(&v["origin"]),
            json_str(&v["mime"]),
            v["size"].as_i64(),
            json_str(&v["created_at"]),
            v["job_id"].as_str()
        ],
    )?;
    Ok(())
}

const SELECT: &str = "SELECT json_object(
    'id',id,'name',name,'filename',filename,'kind',kind,'origin',origin,
    'mime',mime,'size',size,'created_at',created_at,'job_id',job_id,
    'license',json(CASE
        WHEN job_id IS NOT NULL THEN (SELECT snapshot FROM job_licenses WHERE job_id=assets.job_id)
        WHEN origin='generated' THEN (SELECT snapshot FROM retained_asset_licenses WHERE asset_id=assets.id)
    END)
) FROM assets";

// Library cards fetch details on demand. Keep license snapshots out of the page query.
const SUMMARY: &str = "SELECT json_object(
    'id',id,'name',name,'kind',kind,'origin',origin,
    'mime',mime,'size',size,'created_at',created_at,'job_id',job_id
) FROM assets";

pub(super) enum Projection {
    Summary,
    Full,
}

pub fn asset(db: &Connection, id: &str) -> Result<Value> {
    db.query_row(&format!("{SELECT} WHERE id=?"), [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::missing("This media file is no longer available."))
}

pub fn outputs(db: &Connection, id: &str) -> Result<Vec<Value>> {
    let mut st = db.prepare(&format!("{SELECT} WHERE job_id=? ORDER BY rowid"))?;
    Ok(st
        .query_map([id], |r| Ok(public(r.get(0)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) struct Listing {
    conditions: String,
    values: Vec<SqlValue>,
}

impl Listing {
    pub(super) fn new(filter: &Filter) -> Self {
        // Keep the category predicates indexable. Only fixed SQL fragments enter the statement.
        let mut clauses = Vec::new();
        let mut values = Vec::new();
        if let Some(kind) = &filter.kind {
            clauses.push("kind = ?");
            values.push(SqlValue::Text(kind.clone()));
        }
        if let Some(origin) = &filter.origin {
            clauses.push("origin = ?");
            values.push(SqlValue::Text(origin.clone()));
        }
        if !filter.q.trim().is_empty() {
            clauses.push("instr(lower(name), lower(?)) > 0");
            values.push(SqlValue::Text(filter.q.trim().into()));
        }
        if !filter.exclude.is_empty() {
            clauses.push("id NOT IN (SELECT value FROM json_each(?))");
            let ids = Value::Array(filter.exclude.split(',').map(Value::from).collect());
            values.push(SqlValue::Text(ids.to_string()));
        }
        let conditions = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        Self { conditions, values }
    }

    pub(super) fn count(&self, db: &Connection) -> Result<i64> {
        let sql = format!("SELECT count(*) FROM assets{}", self.conditions);
        Ok(db.query_row(&sql, params_from_iter(&self.values), |row| row.get(0))?)
    }

    pub(super) fn list(
        mut self,
        db: &Connection,
        limit: u32,
        offset: u32,
        projection: Projection,
    ) -> Result<Vec<Value>> {
        let select = match projection {
            Projection::Summary => SUMMARY,
            Projection::Full => SELECT,
        };
        let sql = format!(
            "{select}{} ORDER BY created_at DESC, rowid DESC LIMIT ? OFFSET ?",
            self.conditions
        );
        self.values
            .extend([SqlValue::from(limit), SqlValue::from(offset)]);
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(self.values), |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
