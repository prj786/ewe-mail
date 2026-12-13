//! The engine's own tokio runtime. Its watchers (IDLE, Gmail's history poll),
//! its connections and every command live here, whoever calls in: the Tauri
//! build's commands run on Tauri's runtime, the libewe app's tasks on iced's
//! executor, and neither has to be inside this runtime for the engine's
//! `tokio::spawn` to find one (ewe Sync's `sync_core::rt`, the same idea).

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        Builder::new_multi_thread()
            // a few connections, a watcher per account, a poll: two workers
            // are plenty for a window that waits on servers
            .worker_threads(2)
            .thread_name("ewe-mail-rt")
            .enable_all()
            .build()
            .expect("ewe-mail: the engine's runtime")
    })
}

/// Run `f` on the engine's runtime.
pub fn spawn<F>(f: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(f)
}

/// Run `f` on the engine's runtime and wait for it from any executor (a
/// libewe `Task`): tokio's reactor (sockets, processes, timers) is always
/// there for `f`, whatever polls the answer.
pub async fn run<F>(f: F) -> F::Output
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    match spawn(f).await {
        Ok(v) => v,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(e) => panic!("ewe-mail: an engine task was cancelled: {e}"),
    }
}

/// Run `f` to the end on the engine's runtime, from plain code.
pub fn block_on<F: Future>(f: F) -> F::Output {
    runtime().block_on(f)
}
