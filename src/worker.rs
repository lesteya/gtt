//! Фоновые воркеры на `std::thread`: «последний запрос побеждает».
//!
//! Новый запрос заменяет ещё не начатый; результаты устаревших запросов
//! отбрасываются при получении.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

struct Slot<Req> {
    req: Option<(u64, Req)>,
    closed: bool,
}

type Shared<Req> = Arc<(Mutex<Slot<Req>>, Condvar)>;

pub struct Worker<Req, Resp> {
    shared: Shared<Req>,
    rx: Receiver<(u64, Resp)>,
    latest: u64,
    done: u64,
}

impl<Req: Send + 'static, Resp: Send + 'static> Worker<Req, Resp> {
    pub fn spawn(name: &str, mut f: impl FnMut(Req) -> Resp + Send + 'static) -> Self {
        let shared: Shared<Req> = Arc::new((
            Mutex::new(Slot {
                req: None,
                closed: false,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = mpsc::channel();
        let s = Arc::clone(&shared);
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                loop {
                    let (gen_, req) = {
                        let (lock, cv) = &*s;
                        let mut slot = lock.lock().unwrap();
                        loop {
                            if slot.closed {
                                return;
                            }
                            if let Some(r) = slot.req.take() {
                                break r;
                            }
                            slot = cv.wait(slot).unwrap();
                        }
                    };
                    let resp = f(req);
                    if tx.send((gen_, resp)).is_err() {
                        return;
                    }
                }
            })
            .expect("не удалось запустить поток");
        Worker {
            shared,
            rx,
            latest: 0,
            done: 0,
        }
    }

    /// Ставит запрос, заменяя ещё не начатый.
    pub fn request(&mut self, req: Req) {
        self.latest += 1;
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().req = Some((self.latest, req));
        cv.notify_one();
    }

    /// Результат последнего запроса, если он готов. Устаревшие отбрасываются.
    pub fn try_recv(&mut self) -> Option<Resp> {
        loop {
            match self.rx.try_recv() {
                Ok((g, resp)) => {
                    self.done = self.done.max(g);
                    if g == self.latest {
                        return Some(resp);
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return None,
            }
        }
    }

    /// Блокирующее ожидание результата последнего запроса (для тестов и синхронных путей).
    pub fn recv(&mut self) -> Option<Resp> {
        while self.busy() {
            let (g, resp) = self.rx.recv().ok()?;
            self.done = self.done.max(g);
            if g == self.latest {
                return Some(resp);
            }
        }
        None
    }

    /// Есть запрос без результата.
    pub fn busy(&self) -> bool {
        self.done < self.latest
    }
}

impl<Req, Resp> Drop for Worker<Req, Resp> {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut slot) = lock.lock() {
            slot.closed = true;
            slot.req = None;
        }
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn latest_request_wins() {
        let (gate_tx, gate_rx) = channel::<()>();
        let gate = Mutex::new(gate_rx);
        let mut w = Worker::spawn("test", move |x: u32| {
            if x == 1 {
                gate.lock().unwrap().recv().unwrap();
            }
            x * 10
        });
        w.request(1);
        std::thread::sleep(Duration::from_millis(20));
        // Пока первый запрос выполняется, второй заменяется третьим.
        w.request(2);
        w.request(3);
        assert!(w.busy());
        gate_tx.send(()).unwrap();
        assert_eq!(w.recv(), Some(30));
        assert!(!w.busy());
        assert_eq!(w.try_recv(), None);
    }
}
