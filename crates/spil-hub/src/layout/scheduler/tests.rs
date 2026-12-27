use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, timeout},
};

use super::{PressPolicy::*, Submission::*, *};

fn button() -> ButtonId {
    ButtonId::new("desk.light").unwrap()
}

fn record(
    tx: &mpsc::UnboundedSender<usize>,
    value: usize,
) -> impl FnOnce(Cancellation) -> std::future::Ready<()> + use<> {
    let tx = tx.clone();
    move |_| {
        tx.send(value).unwrap();
        std::future::ready(())
    }
}

async fn next(rx: &mut mpsc::UnboundedReceiver<usize>) -> usize {
    timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn surfaces_share_one_fifo_per_id_but_other_buttons_run_independently() {
    let deck = Scheduler::default();
    let tablet = deck.clone();
    let (release, blocked) = oneshot::channel();
    let (tx, mut rx) = mpsc::unbounded_channel();
    assert_eq!(
        deck.submit(button(), Ignore, move |_| async move {
            blocked.await.unwrap();
        }),
        Started
    );
    assert_eq!(tablet.submit(button(), Ignore, record(&tx, 99)), Ignored);
    for i in 1..=MAX_PENDING {
        assert_eq!(tablet.submit(button(), Queue, record(&tx, i)), Queued);
    }
    assert_eq!(deck.submit(button(), Queue, record(&tx, 99)), Full);
    let other = ButtonId::new("hall.light").unwrap();
    assert_eq!(tablet.submit(other, Queue, record(&tx, 0)), Started);
    assert_eq!(next(&mut rx).await, 0);

    release.send(()).unwrap();
    for i in 1..=MAX_PENDING {
        assert_eq!(next(&mut rx).await, i);
    }
    assert_eq!(deck.submit(button(), Cancel, record(&tx, 42)), Started);
    assert_eq!(next(&mut rx).await, 42);
    drop(tx);
    assert_eq!(rx.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn restart_preserves_the_in_flight_action_then_runs_only_the_latest_press() {
    let scheduler = Scheduler::default();
    let (release, blocked) = oneshot::channel();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let action = tx.clone();
    assert_eq!(
        scheduler.submit(button(), Restart, move |cancel| async move {
            action.send(1).unwrap();
            blocked.await.unwrap();
            action.send(2).unwrap();
            if !cancel.cancelled() {
                action.send(99).unwrap();
            }
        }),
        Started
    );
    assert_eq!(next(&mut rx).await, 1);
    assert_eq!(scheduler.submit(button(), Queue, record(&tx, 99)), Queued);
    assert_eq!(scheduler.submit(button(), Restart, record(&tx, 99)), Queued);
    assert_eq!(scheduler.submit(button(), Restart, record(&tx, 3)), Queued);
    tokio::task::yield_now().await;
    release.send(()).unwrap();
    assert_eq!(next(&mut rx).await, 2);
    assert_eq!(next(&mut rx).await, 3);
    drop(tx);
    assert_eq!(rx.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn cancel_wakes_a_delay_and_discards_the_queue_and_cancelling_press() {
    let scheduler = Scheduler::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let action = tx.clone();
    let start = Instant::now();
    let short = Duration::from_millis(100);
    assert_eq!(
        scheduler.submit(button(), Cancel, move |cancel| async move {
            if cancel.delay(short).await {
                action.send(1).unwrap();
            }
            if !cancel.delay(Duration::from_secs(60)).await && cancel.cancelled() {
                action.send(2).unwrap();
            }
        }),
        Started
    );
    assert_eq!(next(&mut rx).await, 1);
    assert!(start.elapsed() >= short);
    let cancelling = Instant::now();
    assert_eq!(scheduler.submit(button(), Queue, record(&tx, 99)), Queued);
    assert_eq!(
        scheduler.submit(button(), Cancel, record(&tx, 99)),
        Cancelled
    );
    drop(tx);
    assert_eq!(next(&mut rx).await, 2);
    assert_eq!(cancelling.elapsed(), Duration::ZERO);
    assert_eq!(rx.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn cancelled_before_first_poll_never_calls_the_job_factory() {
    let scheduler = Scheduler::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    assert_eq!(scheduler.submit(button(), Queue, record(&tx, 99)), Started);
    assert_eq!(
        scheduler.submit(button(), Cancel, record(&tx, 99)),
        Cancelled
    );
    assert_eq!(scheduler.submit(button(), Queue, record(&tx, 1)), Queued);
    drop(tx);
    assert_eq!(next(&mut rx).await, 1);
    assert_eq!(rx.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn active_button_limit_releases_capacity_on_completion() {
    let scheduler = Scheduler::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    for i in 0..MAX_ACTIVE {
        let id = ButtonId::new(i.to_string()).unwrap();
        assert_eq!(scheduler.submit(id, Ignore, record(&tx, 0)), Started);
    }
    assert_eq!(scheduler.submit(button(), Ignore, record(&tx, 99)), Full);
    for _ in 0..MAX_ACTIVE {
        assert_eq!(next(&mut rx).await, 0);
    }
    assert_eq!(scheduler.submit(button(), Ignore, record(&tx, 1)), Started);
    assert_eq!(next(&mut rx).await, 1);
}

#[tokio::test(start_paused = true)]
async fn dropping_last_scheduler_wakes_the_worker_and_releases_pending_jobs() {
    let scheduler = Scheduler::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let running = tx.clone();
    scheduler.submit(button(), Queue, move |cancel| async move {
        running.send(1).unwrap();
        if !cancel.delay(Duration::from_secs(60)).await {
            running.send(2).unwrap();
        }
    });
    assert_eq!(next(&mut rx).await, 1);
    scheduler.submit(button(), Queue, record(&tx, 99));
    drop(tx);
    drop(scheduler);
    assert_eq!(next(&mut rx).await, 2);
    assert_eq!(rx.recv().await, None);
}
