use std::{future::Future, time::Duration};

use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
    time::{advance, Instant},
};

#[tokio::test(start_paused = true)]
async fn novel_aborts_all_late_workers_before_reaping() {
    use novel_service::application::{supervise_workers, WORKER_STOP_GRACE};
    assert_shutdown(supervise_workers, WORKER_STOP_GRACE).await;
}

#[tokio::test(start_paused = true)]
async fn narrative_aborts_all_late_workers_before_reaping() {
    use narrative_service::application::{supervise_workers, WORKER_STOP_GRACE};
    assert_shutdown(supervise_workers, WORKER_STOP_GRACE).await;
}

async fn assert_shutdown<F, Fut>(supervise: F, grace: Duration)
where
    F: Fn(watch::Receiver<bool>, Vec<JoinHandle<()>>, Duration) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut late_completions = Vec::new();
    for close in [false, true] {
        for pending in 0..=4 {
            let (stop, stopped) = watch::channel(false);
            let mut releases = Vec::new();
            let mut notices = Vec::new();
            let mut workers = Vec::new();
            for _ in 0..pending {
                let (worker, release, notice) = controlled_worker();
                workers.push(worker);
                releases.push(release);
                notices.push(notice);
            }
            let (quick, finish_quick, quick_notice) = controlled_worker();
            workers.insert(pending / 2, quick);
            let handles = workers
                .iter()
                .map(JoinHandle::abort_handle)
                .collect::<Vec<_>>();
            let mut supervisor = std::pin::pin!(supervise(stopped, workers, grace));

            assert!(futures::poll!(supervisor.as_mut()).is_pending());
            let _sender = if close {
                drop(stop);
                None
            } else {
                stop.send(true).unwrap();
                Some(stop)
            };
            assert!(futures::poll!(supervisor.as_mut()).is_pending());
            let signalled = Instant::now();
            let step = Duration::from_millis(1);
            advance(grace - step).await;
            assert!(futures::poll!(supervisor.as_mut()).is_pending());
            finish_quick.send(()).unwrap();
            quick_notice.await.expect("in-grace worker must finish");
            assert!(Instant::now() - signalled < grace);

            if pending == 0 {
                assert!(futures::poll!(supervisor.as_mut()).is_ready());
                assert!(handles.iter().all(|handle| handle.is_finished()));
                continue;
            }

            advance(2 * step).await;
            assert!(futures::poll!(supervisor.as_mut()).is_pending());
            // Leave the supervisor unpolled while children can run or be dropped.
            for release in releases {
                let _ = release.send(());
            }
            let mut completed = 0;
            for notice in notices {
                completed += usize::from(notice.await.is_ok());
            }
            if completed != 0 {
                late_completions.push((close, pending, completed));
            }

            supervisor.await;
            assert!(handles.iter().all(|handle| handle.is_finished()));
        }
    }
    assert!(late_completions.is_empty(), "workers completed after deadline (sender closed, pending, completed): {late_completions:?}");
}

fn controlled_worker() -> (JoinHandle<()>, oneshot::Sender<()>, oneshot::Receiver<()>) {
    let (release, proceed) = oneshot::channel();
    let (done, notice) = oneshot::channel();
    let worker = tokio::spawn(async move {
        proceed.await.unwrap();
        let _ = done.send(());
    });
    (worker, release, notice)
}
