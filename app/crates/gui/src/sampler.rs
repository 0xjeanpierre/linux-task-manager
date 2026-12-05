//! Thread de amostragem: lê o /proc no intervalo escolhido e entrega cada
//! [`Snapshot`] à interface por um canal. A interface só atualiza modelos.

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use cp_core::HostRoot;
use cp_core::monitor::{Sampler, Snapshot};

pub enum Control {
    /// Novo intervalo em ms; 0 = pausar.
    Interval(u64),
    /// Amostra agora (ex.: logo após finalizar um processo).
    Now,
}

#[derive(Clone)]
pub struct Handle {
    tx: mpsc::Sender<Control>,
}

impl Handle {
    pub fn set_interval(&self, ms: u64) {
        let _ = self.tx.send(Control::Interval(ms));
    }
    pub fn refresh(&self) {
        let _ = self.tx.send(Control::Now);
    }
}

pub fn spawn(interval_ms: u64) -> (Handle, async_channel::Receiver<Arc<Snapshot>>) {
    let (ctl_tx, ctl_rx) = mpsc::channel::<Control>();
    // capacidade 1: se a interface atrasar, a thread espera em vez de acumular
    let (tx, rx) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("amostragem".into())
        .spawn(move || {
            let mut sampler = Sampler::new(HostRoot::system(), true);
            let mut interval = interval_ms;
            let mut first = true;
            loop {
                if tx.send_blocking(Arc::new(sampler.sample())).is_err() {
                    break; // janela fechada
                }
                // segunda amostra logo em seguida: a primeira não tem base para CPU%
                let wait = if first {
                    if interval > 0 { interval.min(300) } else { 300 }
                } else {
                    interval
                };
                first = false;
                let msg = if wait == 0 {
                    ctl_rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    ctl_rx.recv_timeout(Duration::from_millis(wait))
                };
                match msg {
                    Ok(Control::Interval(ms)) => interval = ms,
                    Ok(Control::Now) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("thread de amostragem");
    (Handle { tx: ctl_tx }, rx)
}
