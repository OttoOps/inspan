use tokio::sync::watch;

#[derive(Clone, Copy, Default)]
struct Calls {
    draining: bool,
    in_flight: usize,
}

pub struct Drain(watch::Sender<Calls>);

pub struct Call(watch::Sender<Calls>);

impl Default for Drain {
    fn default() -> Self {
        Drain(watch::channel(Calls::default()).0)
    }
}

impl Drain {
    pub fn admit(&self) -> Option<Call> {
        let mut admitted = false;
        self.0.send_if_modified(|c| {
            admitted = !c.draining;
            if admitted {
                c.in_flight += 1;
            }
            admitted
        });
        admitted.then(|| Call(self.0.clone()))
    }

    pub fn draining(&self) -> bool {
        self.0.borrow().draining
    }

    pub fn in_flight(&self) -> usize {
        self.0.borrow().in_flight
    }

    pub async fn finish(&self) {
        self.0.send_modify(|c| c.draining = true);
        let _ = self.0.subscribe().wait_for(|c| c.in_flight == 0).await;
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.0.send_modify(|c| c.in_flight -= 1);
    }
}
