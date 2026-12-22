use tokio::sync::watch;

#[derive(Clone, Copy, Default)]
struct Calls {
    draining: bool,
    held: bool,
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
            admitted = !c.draining && !c.held;
            if admitted {
                c.in_flight += 1;
            }
            admitted
        });
        admitted.then(|| Call(self.0.clone()))
    }

    pub fn draining(&self) -> bool {
        let c = self.0.borrow();
        c.draining || c.held
    }

    pub fn in_flight(&self) -> usize {
        self.0.borrow().in_flight
    }

    pub async fn quiet(&self) {
        let _ = self.0.subscribe().wait_for(|c| c.in_flight == 0).await;
    }

    pub fn hold_if_quiet(&self) -> bool {
        let mut quiet = false;
        self.0.send_if_modified(|c| {
            quiet = c.in_flight == 0;
            quiet && !std::mem::replace(&mut c.held, true)
        });
        quiet
    }

    pub fn release(&self) {
        self.0.send_if_modified(|c| std::mem::take(&mut c.held));
    }

    pub async fn finish(&self) {
        self.0.send_modify(|c| c.draining = true);
        self.quiet().await;
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.0.send_modify(|c| c.in_flight -= 1);
    }
}
