//! Memory engine: durable facts with ranking, supersession and a secret filter.
//! Works with no model and no network (MEM-13).
#![forbid(unsafe_code)]

use caius_store::{Memory, Store, StoreError};
use caius_types::{estimate_tokens, new_id, now_ms, secret};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("not saved: this looks like it contains a {0}. Memory never stores secrets.")]
    Secret(String),
    #[error("{0}")]
    Invalid(&'static str),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    UserSaid,
    ModelInferred,
    Imported,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Origin::UserSaid => "user_said",
            Origin::ModelInferred => "model_inferred",
            Origin::Imported => "imported",
        }
    }
}

pub struct NewFact<'a> {
    pub subject: &'a str,
    pub fact: &'a str,
    pub origin: Origin,
    pub project: Option<&'a str>,
    /// Set to limit the fact to one session.
    pub session: Option<&'a str>,
    pub source_msg: Option<&'a str>,
}

fn check(subject: &str, fact: &str) -> Result<(), MemoryError> {
    if subject.trim().is_empty() || fact.trim().is_empty() {
        return Err(MemoryError::Invalid("a memory needs a subject and a fact"));
    }
    if fact.len() > 2000 || subject.len() > 200 {
        return Err(MemoryError::Invalid("too long: save one short fact at a time"));
    }
    match secret::scan(&format!("{subject}: {fact}")).first() {
        Some(k) => Err(MemoryError::Secret(k.to_string())),
        None => Ok(()),
    }
}

/// Save a fact. An older active fact on the same subject and scope is superseded (MEM-09).
pub fn save(store: &Store, f: &NewFact) -> Result<Memory, MemoryError> {
    check(f.subject, f.fact)?;
    let scope = if f.session.is_some() {
        "session"
    } else if f.project.is_some() {
        "project"
    } else {
        "global"
    };
    let m = Memory {
        id: new_id(),
        scope: scope.into(),
        project_id: f.project.map(Into::into),
        session_id: f.session.map(Into::into),
        subject: f.subject.trim().into(),
        fact: f.fact.trim().into(),
        origin: f.origin.as_str().into(),
        source_msg: f.source_msg.map(Into::into),
        superseded_by: None,
        created_at: now_ms(),
        last_used_at: None,
        use_count: 0,
        pinned: false,
    };
    store.insert_memory(&m)?;
    store.supersede(&m)?;
    Ok(m)
}

pub fn edit(store: &Store, id: &str, fact: &str) -> Result<(), MemoryError> {
    check(&store.memory(id)?.subject, fact)?;
    Ok(store.update_memory(id, fact)?)
}

fn score(m: &Memory, text_rank: f64, now: i64) -> f64 {
    let scope = match m.scope.as_str() {
        "session" => 1.5,
        "project" => 1.0,
        _ => 0.5,
    };
    let origin = match m.origin.as_str() {
        "user_said" => 1.0,
        "imported" => 0.5,
        _ => 0.0,
    };
    let days = (now - m.last_used_at.unwrap_or(m.created_at)).max(0) as f64 / 86_400_000.0;
    let recency = 0.5_f64.powf(days / 60.0);
    let used = (m.use_count as f64).ln_1p().min(3.0) * 0.2;
    text_rank * 2.0 + scope + origin + recency + used + if m.pinned { 5.0 } else { 0.0 }
}

/// Best facts for a request, within a token budget (spec 14.5).
pub fn retrieve(
    store: &Store,
    query: &str,
    project: Option<&str>,
    session: Option<&str>,
    budget: u32,
) -> Result<Vec<Memory>, MemoryError> {
    let now = now_ms();
    let mut c: Vec<(f64, Memory)> =
        store.memory_candidates(query, project, session)?.into_iter().map(|(m, r)| (score(&m, r, now), m)).collect();
    c.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let mut left = budget;
    let mut out = vec![];
    for (_, m) in c {
        let cost = estimate_tokens(&m.subject) + estimate_tokens(&m.fact) + 6;
        if cost <= left {
            left -= cost;
            out.push(m);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("t.db"), &d.path().join("b")).unwrap();
        (d, s)
    }
    fn fact<'a>(subject: &'a str, fact: &'a str, origin: Origin, project: Option<&'a str>) -> NewFact<'a> {
        NewFact { subject, fact, origin, project, session: None, source_msg: None }
    }

    #[test]
    fn newer_fact_supersedes_and_forget_removes_history() {
        let (_d, s) = store();
        save(&s, &fact("database", "uses Postgres", Origin::UserSaid, None)).unwrap();
        let new = save(&s, &fact("Database", "uses SQLite", Origin::UserSaid, None)).unwrap();
        let got = retrieve(&s, "which database", None, None, 500).unwrap();
        assert_eq!(got.iter().map(|m| m.fact.as_str()).collect::<Vec<_>>(), ["uses SQLite"]);
        assert_eq!(s.memories(None, true).unwrap().len(), 2, "history kept");
        s.forget_memory(&new.id).unwrap();
        assert!(s.memories(None, true).unwrap().is_empty());
        assert!(retrieve(&s, "Postgres SQLite", None, None, 500).unwrap().is_empty());
    }

    #[test]
    fn secrets_are_refused() {
        let (_d, s) = store();
        let e = save(&s, &fact("login", "password: correcthorse9", Origin::UserSaid, None)).unwrap_err();
        assert!(matches!(e, MemoryError::Secret(_)));
        assert!(s.memories(None, true).unwrap().is_empty());
    }

    #[test]
    fn ranking_scope_budget_and_pins() {
        let (_d, s) = store();
        let p = s.create_project("p", "", None).unwrap();
        let other = s.create_project("q", "", None).unwrap();
        save(&s, &fact("tests a", "run tests with cargo", Origin::ModelInferred, Some(&p))).unwrap();
        save(&s, &fact("tests b", "run tests with nextest", Origin::UserSaid, Some(&p))).unwrap();
        save(&s, &fact("tests c", "run tests with make", Origin::UserSaid, Some(&other))).unwrap();
        let pin = save(&s, &fact("style", "prefers short answers", Origin::UserSaid, None)).unwrap();
        s.pin_memory(&pin.id, true).unwrap();
        let got = retrieve(&s, "run the tests", Some(&p), None, 500).unwrap();
        let facts: Vec<_> = got.iter().map(|m| m.fact.as_str()).collect();
        assert_eq!(facts, ["prefers short answers", "run tests with nextest", "run tests with cargo"]);
        assert_eq!(retrieve(&s, "run the tests", Some(&p), None, 20).unwrap().len(), 1);
    }
}
