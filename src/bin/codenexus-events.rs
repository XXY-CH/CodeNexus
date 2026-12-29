use std::{sync::mpsc, time::Duration};

use codenexus_core::runtime::{shutdown_signal, store::Store, Result};

const USAGE: &str =
    "usage: codenexus-events [--backfill] [--once | --drain | --status | --prune] [--batch-size 1..65535] [--retention-days 1..36500]";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Poll,
    Once,
    Drain,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut mode = Mode::Poll;
    let mut backfill = false;
    let mut status = false;
    let mut prune = false;
    let mut batch_size = 256;
    let mut retention_days = 30;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--once" if mode == Mode::Poll => mode = Mode::Once,
            "--drain" if mode == Mode::Poll => mode = Mode::Drain,
            "--status" if mode == Mode::Poll => status = true,
            "--prune" if mode == Mode::Poll => prune = true,
            "--backfill" => backfill = true,
            "--batch-size" => {
                batch_size = args
                    .next()
                    .ok_or(USAGE)?
                    .parse::<u16>()
                    .map_err(|_| USAGE)?;
                if batch_size == 0 {
                    return Err(USAGE.into());
                }
            }
            "--retention-days" => {
                retention_days = args
                    .next()
                    .ok_or(USAGE)?
                    .parse::<u32>()
                    .map_err(|_| USAGE)?;
                if retention_days == 0 || retention_days > 36500 {
                    return Err(USAGE.into());
                }
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => return Err(USAGE.into()),
        }
    }
    if (status || prune) && (backfill || mode != Mode::Poll || (status && prune)) {
        return Err(USAGE.into());
    }
    let url = std::env::var("CODENEXUS_EVENTS_DATABASE_URL")
        .or_else(|_| std::env::var("CODENEXUS_DATABASE_URL"))?;
    let (stop, shutdown) = mpsc::channel();
    let mut worker = tokio::task::spawn_blocking(move || {
        let mut store = Store::connect(&url)?;
        if status {
            let (pending, oldest_age, latest_published) = store.judge_events_status()?;
            let latest_published = latest_published
                .and_then(|timestamp| timestamp.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|age| age.as_secs())
                .map_or_else(|| "none".to_owned(), |seconds| seconds.to_string());
            println!("pending={pending} oldest_pending_age_seconds={} latest_published_at_unix_seconds={latest_published}",
                oldest_age.map(|age| age.as_secs()).map_or_else(|| "none".to_owned(), |age| age.to_string()));
            return Ok(());
        }
        if prune {
            let deleted = store.prune_judge_events(retention_days, batch_size)?;
            println!("pruned={deleted} retention_days={retention_days} batch_limit={batch_size}");
            return Ok(());
        }
        if backfill {
            let mut cursor = None;
            let mut inserted = 0;
            loop {
                if shutdown.try_recv().is_ok() {
                    println!("backfill interrupted, inserted={inserted}");
                    return Ok(());
                }
                let (next, count) = store.backfill_judge_events(cursor.as_deref(), batch_size)?;
                inserted += count;
                cursor = next;
                if cursor.is_none() {
                    break;
                }
            }
            println!("backfilled={inserted}");
            if mode == Mode::Poll {
                return Ok(());
            }
        }
        let mut published = 0;
        while shutdown.try_recv().is_err() {
            let count = store.deliver_judge_events(batch_size)?;
            published += count;
            if mode == Mode::Once || (mode == Mode::Drain && count == 0) {
                break;
            }
            if count == 0 && shutdown.recv_timeout(Duration::from_millis(500)).is_ok() {
                break;
            }
        }
        println!("published={published}");
        Ok(())
    });
    tokio::select! {
        result = &mut worker => result?,
        _ = shutdown_signal() => {
            let _ = stop.send(());
            worker.await?
        }
    }
}
