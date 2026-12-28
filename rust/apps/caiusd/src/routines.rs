//! Runs scheduled routines.
use crate::Daemon;
use anyhow::Result;
use caius_agent::RunOptions;
use caius_protocol::ServerEvent;
use caius_scheduler::{Due, due};
use caius_store::Routine;
use caius_types::{Block, Mode, now_ms};
use std::sync::Arc;
use std::time::Duration;

/// Tools a routine gets unless the user lists others: reading only (RT-02).
pub(crate) const READ_ONLY: &[&str] = &[
    "read_file",
    "list_dir",
    "glob",
    "search",
    "git_status",
    "git_diff",
    "git_log",
    "find_symbol",
    "use_skill",
    "create_artifact",
];

pub(crate) async fn ticker(d: Arc<Daemon>) {
    loop {
        tokio::select! { () = d.stop.cancelled() => return, () = tokio::time::sleep(Duration::from_secs(20)) => {} }
        if let Err(e) = tick(&d) {
            tracing::error!("routines: {e:#}");
        }
    }
}

fn tick(d: &Arc<Daemon>) -> Result<()> {
    let store = &d.engine.store;
    for r in store.routines()?.into_iter().filter(|r| r.enabled) {
        let last = jiff::Timestamp::from_millisecond(r.last_run_at.unwrap_or_else(now_ms))?
            .to_zoned_datetime(jiff::tz::TimeZone::system());
        match due(&r.cron, last, &jiff::ZonedDateTime::now(), r.run_missed)? {
            Due::No => {}
            Due::Skip => store.mark_routine(&r.id, now_ms())?,
            Due::Run => {
                // Marked first, so a slow run cannot start twice.
                store.mark_routine(&r.id, now_ms())?;
                start(d.clone(), r)?;
            }
        }
    }
    Ok(())
}

/// Start a routine now. Returns its session. Approvals pause it like any other run (RT-03).
pub(crate) fn start(d: Arc<Daemon>, r: Routine) -> Result<String> {
    let s = d.engine.create_session(None, Mode::Code, Some(&r.cwd), false)?;
    d.engine.store.set_title(&s.id, &format!("Routine: {}", r.name))?;
    let run = d.engine.store.start_routine_run(&r.id, &s.id)?;
    let mut ev = d.engine.subscribe();
    d.engine.send(
        &s.id,
        vec![Block::Text { text: r.prompt.clone() }],
        RunOptions { only_tools: Some(r.tools.clone()), ..Default::default() },
    )?;
    let sid = s.id.clone();
    tokio::spawn(async move {
        let result = loop {
            match ev.recv().await {
                Ok(e) if e.session == s.id => {
                    if let ServerEvent::RunFinished { reason, detail, .. } = e.event {
                        break format!("{}: {detail}", reason.as_str());
                    }
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break "daemon stopped".into(),
            }
        };
        if let Err(e) = d.engine.store.end_routine_run(&run, &result) {
            tracing::error!("routine history: {e}");
        }
    });
    Ok(sid)
}
