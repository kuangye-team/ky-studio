use super::storage::component;
use crate::{
    data::{Value, base},
    error::{Error, Result},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct FileQuery {
    pub folder: String,
    pub q: String,
    pub folders_only: bool,
    offset: usize,
    limit: usize,
}

impl Default for FileQuery {
    fn default() -> Self {
        Self {
            folder: String::new(),
            q: String::new(),
            folders_only: false,
            offset: 0,
            limit: 100,
        }
    }
}

impl FileQuery {
    pub fn checked(mut self) -> Result<Self> {
        if !(1..=100).contains(&self.limit)
            || self.offset.checked_add(self.limit).is_none()
            || (!self.folder.is_empty() && !self.folder.split('/').all(component))
            || self.q.chars().count() > 256
            || (self.folders_only && !self.q.trim().is_empty())
            || self.q.chars().any(char::is_control)
        {
            return Err(Error::invalid("Choose a valid file or folder."));
        }
        self.q = self.q.trim().to_lowercase();
        if !self.q.is_empty() {
            self.folder.clear();
        }
        Ok(self)
    }

    pub fn matches(&self, path: &str, folder: bool) -> bool {
        if self.folders_only && !folder {
            return false;
        }
        if !self.q.is_empty() {
            return !folder && path.to_lowercase().contains(&self.q);
        }
        path.rsplit_once('/').map_or("", |(parent, _)| parent) == self.folder
    }
}

// Keep numeric runs in filename order without parsing them into fixed-width integers.
fn name_key(path: &str) -> String {
    static DIGITS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("[0-9]+").unwrap());
    DIGITS
        .replace_all(&base(path).to_lowercase(), |m: &regex::Captures| {
            let n = m[0].trim_start_matches('0');
            format!("{:05}{n}", n.len())
        })
        .into_owned()
}

// Keep only the requested prefix while scanning. Directories precede files,
// media are newest first, and a location index disambiguates model roots.
type SortKey = (bool, Reverse<u64>, String, String, usize);

pub(crate) struct Listing {
    rows: BTreeMap<SortKey, Value>,
    folders: BTreeMap<String, bool>,
    total: usize,
    end: usize,
    pub destination: Option<String>,
    pub editable: bool,
}

impl Listing {
    pub fn new(query: &FileQuery) -> Self {
        Self {
            rows: BTreeMap::new(),
            folders: BTreeMap::new(),
            total: 0,
            end: query.offset + query.limit,
            destination: None,
            editable: false,
        }
    }

    pub fn folder(&mut self, path: &str, writable: bool) {
        *self.folders.entry(path.into()).or_default() |= writable;
    }

    pub fn file(
        &mut self,
        path: &str,
        index: usize,
        mtime: Option<f64>,
        row: impl FnOnce() -> Value,
    ) {
        let time = (mtime.unwrap_or(0.) * 1_000_000.) as u64;
        self.insert(
            (true, Reverse(time), name_key(path), path.into(), index),
            row,
        );
    }

    fn insert(&mut self, key: SortKey, row: impl FnOnce() -> Value) {
        if self.rows.len() == self.end && self.rows.last_key_value().is_some_and(|(k, _)| k < &key)
        {
            self.total += 1;
            return;
        }
        if self.rows.insert(key, row()).is_none() {
            self.total += 1;
        }
        if self.rows.len() > self.end {
            self.rows.pop_last();
        }
    }

    pub fn response(mut self, query: &FileQuery, revision: &str, limited: bool) -> Value {
        for (path, writable) in std::mem::take(&mut self.folders) {
            self.insert(
                (false, Reverse(0), name_key(&path), path.clone(), 0),
                || json!({"path":path, "directory":true, "read_only":!writable}),
            );
        }
        let items = self
            .rows
            .into_values()
            .skip(query.offset)
            .collect::<Vec<_>>();
        let mut destinations = self.destination.into_iter().collect::<BTreeSet<_>>();
        for item in &items {
            if item["directory"] == true && item["read_only"] == false {
                destinations.insert(item["path"].as_str().unwrap().to_owned());
            }
        }
        let mut features = vec![];
        if !destinations.is_empty() {
            features.push("upload");
        }
        if self.editable {
            features.extend(["rename", "delete"]);
        }
        json!({
            "items": items,
            "total": self.total,
            "next_offset": (self.end < self.total).then_some(self.end),
            "destinations": destinations,
            "features": features,
            "revision": revision,
            "limited": limited,
        })
    }
}
