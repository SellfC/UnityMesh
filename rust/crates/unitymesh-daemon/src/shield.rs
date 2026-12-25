use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GateState {
    running: bool,
    vpn_active: bool,
    backend_ready: bool,
}

struct SessionEntry {
    listen_port: u16,
    cancel: Option<oneshot::Sender<()>>,
}

struct SessionRegistry {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<u64, SessionEntry>>,
}

impl SessionRegistry {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    fn register(&self, listen_port: u16) -> (u64, oneshot::Receiver<()>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut map) = self.sessions.lock() {
            map.insert(
                id,
                SessionEntry {
                    listen_port,
                    cancel: Some(tx),
                },
            );
        }
        (id, rx)
    }

    fn unregister(&self, id: u64) {
        if let Ok(mut map) = self.sessions.lock() {
            map.remove(&id);
        }
    }

    fn count(&self) -> usize {
        self.sessions.lock().map(|m| m.len()).unwrap_or(0)
    }

    fn cancel_all(&self) {
        let entries: Vec<SessionEntry> = {
            let Ok(mut map) = self.sessions.lock() else {
                return;
            };
            map.drain().map(|(_, v)| v).collect()
        };
        for mut e in entries {
            if let Some(tx) = e.cancel.take() {
                let _ = tx.send(());
            }
        }
    }

    fn cancel_port(&self, port: u16) {
        let mut to_cancel = Vec::new();
        if let Ok(mut map) = self.sessions.lock() {
            let keys: Vec<u64> = map
                .iter()
                .filter_map(|(&id, e)| (e.listen_port == port).then_some(id))
                .collect();
            for k in keys {
                if let Some(e) = map.remove(&k) {
                    to_cancel.push(e);
                }
            }
        }
        for mut e in to_cancel {
            if let Some(tx) = e.cancel.take() {
                let _ = tx.send(());
            }
        }
    }
}

struct SessionGuard {
    registry: Arc<SessionRegistry>,
    id: u64,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.registry.unregister(self.id);
    }
}

/// Async Tokio port of `UnityMeshHttpProxyShield` (`127.0.0.1:10813 -> 127.0.0.1:10894`).
pub struct HttpProxyShield {
    gate_tx: watch::Sender<GateState>,
    _gate_rx: watch::Receiver<GateState>,
    sessions: Arc<SessionRegistry>,
    listen_port: AtomicU16,
    backend_port: AtomicU16,
    accept_task: Mutex<Option<JoinHandle<()>>>,
}

impl HttpProxyShield {
    pub fn new(default_listen_port: u16, default_backend_port: u16) -> Arc<Self> {
        let (gate_tx, gate_rx) = watch::channel(GateState {
            running: false,
            vpn_active: false,
            backend_ready: false,
        });
        Arc::new(Self {
            gate_tx,
            _gate_rx: gate_rx,
            sessions: Arc::new(SessionRegistry::new()),
            listen_port: AtomicU16::new(default_listen_port),
            backend_port: AtomicU16::new(default_backend_port),
            accept_task: Mutex::new(None),
        })
    }

    pub fn is_vpn_active(&self) -> bool {
        self.gate_tx.borrow().vpn_active
    }

    pub fn is_backend_ready(&self) -> bool {
        self.gate_tx.borrow().backend_ready
    }

    pub fn is_listening(&self) -> bool {
        let running = self.gate_tx.borrow().running;
        let has_task = self
            .accept_task
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|h| !h.is_finished()))
            .unwrap_or(false);
        running && has_task
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.count()
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port.load(Ordering::Acquire)
    }

    pub async fn start(self: &Arc<Self>, listen_port: u16, backend_port: u16) -> io::Result<()> {
        if self.is_listening() {
            return Ok(());
        }
        let listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, listen_port))).await?;
        let actual_port = listener.local_addr()?.port();
        self.listen_port.store(actual_port, Ordering::Release);
        self.backend_port.store(backend_port, Ordering::Release);
        self.gate_tx.send_replace(GateState {
            running: true,
            vpn_active: false,
            backend_ready: false,
        });

        let this = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let mut gate_rx = this.gate_tx.subscribe();
            loop {
                if !gate_rx.borrow().running {
                    break;
                }
                tokio::select! {
                    res = listener.accept() => {
                        match res {
                            Ok((client, _)) => {
                                let shield = Arc::clone(&this);
                                tokio::spawn(async move {
                                    shield.handle_client(client).await;
                                });
                            }
                            Err(_) => {
                                if !this.gate_tx.borrow().running {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(25)).await;
                            }
                        }
                    }
                    _ = gate_rx.changed() => {
                        if !gate_rx.borrow().running {
                            break;
                        }
                    }
                }
            }
        });

        if let Ok(mut guard) = self.accept_task.lock() {
            *guard = Some(handle);
        }
        Ok(())
    }

    pub fn stop(&self) {
        self.gate_tx.send_modify(|s| {
            s.running = false;
            s.vpn_active = false;
            s.backend_ready = false;
        });
        if let Ok(mut guard) = self.accept_task.lock() {
            if let Some(h) = guard.take() {
                h.abort();
            }
        }
        self.sessions.cancel_all();
    }

    pub fn set_vpn_active(&self, active: bool) {
        if active {
            self.gate_tx.send_modify(|s| {
                s.vpn_active = true;
            });
        } else {
            self.gate_tx.send_modify(|s| {
                s.vpn_active = false;
                s.backend_ready = false;
            });
            self.sessions.cancel_all();
        }
    }

    pub fn begin_recovery(&self) {
        self.gate_tx.send_modify(|s| {
            s.backend_ready = false;
        });
        self.sessions.cancel_all();
    }

    pub fn set_backend_ready(&self, ready: bool) {
        self.gate_tx.send_modify(|s| {
            s.backend_ready = ready;
        });
    }

    async fn handle_client(&self, mut client: TcpStream) {
        let _ = client.set_nodelay(true);
        let init_state = *self.gate_tx.borrow();
        if !init_state.running || (!init_state.vpn_active && !init_state.backend_ready) {
            return;
        }

        let lp = self.listen_port.load(Ordering::Acquire);
        let (sess_id, mut cancel_rx) = self.sessions.register(lp);
        let _guard = SessionGuard {
            registry: Arc::clone(&self.sessions),
            id: sess_id,
        };

        let mut gate_rx = self.gate_tx.subscribe();
        let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let st = *gate_rx.borrow();
            if !st.running || !st.vpn_active {
                return;
            }
            if st.backend_ready {
                break;
            }
            tokio::select! {
                _ = &mut cancel_rx => return,
                res = tokio::time::timeout_at(wait_deadline, gate_rx.changed()) => {
                    match res {
                        Ok(Ok(())) => continue,
                        _ => return,
                    }
                }
            }
        }

        let bp = self.backend_port.load(Ordering::Acquire);
        let mut backend = None;
        for _ in 0..5 {
            let st = *self.gate_tx.borrow();
            if !st.running || !st.vpn_active {
                return;
            }
            match TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, bp))).await {
                Ok(b) => {
                    let _ = b.set_nodelay(true);
                    backend = Some(b);
                    break;
                }
                Err(_) => {
                    tokio::select! {
                        _ = &mut cancel_rx => return,
                        _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                    }
                }
            }
        }
        let Some(mut backend) = backend else {
            return;
        };

        let st = *self.gate_tx.borrow();
        if !st.running || !st.vpn_active || !st.backend_ready {
            return;
        }

        tokio::select! {
            _ = &mut cancel_rx => {}
            _ = tokio::io::copy_bidirectional(&mut client, &mut backend) => {}
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AppShieldPortSpec {
    pub listen_port: u16,
    pub backend_port: u16,
    pub is_socks: bool,
    pub strict_vpn_only: bool,
}

struct PortSlotState {
    listen_port: u16,
    backend_port: AtomicU16,
    is_socks: AtomicBool,
    strict_vpn_only: AtomicBool,
    active: AtomicBool,
}

struct ActivePortSlot {
    state: Arc<PortSlotState>,
    stop_tx: watch::Sender<bool>,
    accept_task: JoinHandle<()>,
}

/// Async Tokio port of `UnityMeshAppProxyShield` managing all app-facing SOCKS5/HTTP ports.
pub struct AppProxyShield {
    gate_tx: watch::Sender<GateState>,
    _gate_rx: watch::Receiver<GateState>,
    ports: Mutex<HashMap<u16, ActivePortSlot>>,
    sessions: Arc<SessionRegistry>,
}

impl AppProxyShield {
    pub fn new() -> Arc<Self> {
        let (gate_tx, gate_rx) = watch::channel(GateState {
            running: true,
            vpn_active: false,
            backend_ready: false,
        });
        Arc::new(Self {
            gate_tx,
            _gate_rx: gate_rx,
            ports: Mutex::new(HashMap::new()),
            sessions: Arc::new(SessionRegistry::new()),
        })
    }

    pub fn is_vpn_active(&self) -> bool {
        self.gate_tx.borrow().vpn_active
    }

    pub fn is_backend_ready(&self) -> bool {
        self.gate_tx.borrow().backend_ready
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.count()
    }

    pub fn listening_port_count(&self) -> usize {
        self.ports
            .lock()
            .map(|m| {
                m.values()
                    .filter(|s| s.state.active.load(Ordering::Acquire))
                    .count()
            })
            .unwrap_or(0)
    }

    pub fn is_port_listening(&self, port: u16) -> bool {
        self.ports
            .lock()
            .ok()
            .and_then(|m| {
                m.get(&port)
                    .map(|s| s.state.active.load(Ordering::Acquire) && !s.accept_task.is_finished())
            })
            .unwrap_or(false)
    }

    pub async fn sync_ports(self: &Arc<Self>, specs: &[AppShieldPortSpec]) -> usize {
        self.gate_tx.send_modify(|s| s.running = true);

        let desired_set: HashSet<u16> = specs
            .iter()
            .filter(|s| s.listen_port > 0 && s.backend_port > 0)
            .map(|s| s.listen_port)
            .collect();

        let mut removed_ports = Vec::new();
        let mut to_bind = Vec::new();
        let mut rebind_aborted = Vec::new();

        {
            let Ok(mut map) = self.ports.lock() else {
                return 0;
            };
            let existing_keys: Vec<u16> = map.keys().copied().collect();
            for ep in existing_keys {
                if !desired_set.contains(&ep) {
                    if let Some(old) = map.remove(&ep) {
                        old.state.active.store(false, Ordering::Release);
                        let _ = old.stop_tx.send(true);
                        old.accept_task.abort();
                        removed_ports.push(ep);
                    }
                }
            }

            for spec in specs {
                if spec.listen_port == 0 || spec.backend_port == 0 {
                    continue;
                }
                if let Some(existing) = map.get(&spec.listen_port) {
                    if existing.state.active.load(Ordering::Acquire)
                        && !existing.accept_task.is_finished()
                    {
                        existing
                            .state
                            .backend_port
                            .store(spec.backend_port, Ordering::Release);
                        existing
                            .state
                            .is_socks
                            .store(spec.is_socks, Ordering::Release);
                        existing
                            .state
                            .strict_vpn_only
                            .store(spec.strict_vpn_only, Ordering::Release);
                        continue;
                    }
                }
                if let Some(old) = map.remove(&spec.listen_port) {
                    old.state.active.store(false, Ordering::Release);
                    let _ = old.stop_tx.send(true);
                    old.accept_task.abort();
                    rebind_aborted.push(old.accept_task);
                }
                to_bind.push(*spec);
            }
        }

        for rp in removed_ports {
            self.close_port_sessions(rp);
        }
        // Await aborted accept loops before re-binding the same port to avoid WSAEADDRINUSE.
        for h in rebind_aborted {
            let _ = tokio::time::timeout(Duration::from_millis(150), h).await;
        }

        for spec in to_bind {
            let Ok(listener) =
                TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, spec.listen_port))).await
            else {
                continue;
            };
            let slot_state = Arc::new(PortSlotState {
                listen_port: spec.listen_port,
                backend_port: AtomicU16::new(spec.backend_port),
                is_socks: AtomicBool::new(spec.is_socks),
                strict_vpn_only: AtomicBool::new(spec.strict_vpn_only),
                active: AtomicBool::new(true),
            });
            let (stop_tx, mut stop_rx) = watch::channel(false);
            let this = Arc::clone(self);
            let slot_for_task = Arc::clone(&slot_state);
            let accept_task = tokio::spawn(async move {
                loop {
                    if !this.gate_tx.borrow().running
                        || !slot_for_task.active.load(Ordering::Acquire)
                        || *stop_rx.borrow()
                    {
                        break;
                    }
                    tokio::select! {
                        res = listener.accept() => {
                            match res {
                                Ok((client, _)) => {
                                    let shield = Arc::clone(&this);
                                    let slot = Arc::clone(&slot_for_task);
                                    tokio::spawn(async move {
                                        shield.handle_client(slot, client).await;
                                    });
                                }
                                Err(_) => {
                                    if !this.gate_tx.borrow().running || !slot_for_task.active.load(Ordering::Acquire) {
                                        break;
                                    }
                                    tokio::time::sleep(Duration::from_millis(25)).await;
                                }
                            }
                        }
                        _ = stop_rx.changed() => {
                            if *stop_rx.borrow() {
                                break;
                            }
                        }
                    }
                }
                slot_for_task.active.store(false, Ordering::Release);
            });

            if let Ok(mut map) = self.ports.lock() {
                map.insert(
                    spec.listen_port,
                    ActivePortSlot {
                        state: slot_state,
                        stop_tx,
                        accept_task,
                    },
                );
            }
        }

        self.listening_port_count()
    }

    pub fn stop(&self) {
        self.gate_tx.send_modify(|s| {
            s.running = false;
            s.vpn_active = false;
            s.backend_ready = false;
        });
        let old_slots: Vec<ActivePortSlot> = {
            let Ok(mut map) = self.ports.lock() else {
                return;
            };
            map.drain().map(|(_, v)| v).collect()
        };
        for slot in old_slots {
            slot.state.active.store(false, Ordering::Release);
            let _ = slot.stop_tx.send(true);
            slot.accept_task.abort();
        }
        self.sessions.cancel_all();
    }

    pub fn set_vpn_active(&self, active: bool) {
        if active {
            self.gate_tx.send_modify(|s| {
                s.vpn_active = true;
            });
        } else {
            self.gate_tx.send_modify(|s| {
                s.vpn_active = false;
                s.backend_ready = false;
            });
            self.sessions.cancel_all();
        }
    }

    pub fn begin_recovery(&self) {
        self.gate_tx.send_modify(|s| {
            s.backend_ready = false;
        });
        self.sessions.cancel_all();
    }

    pub fn set_backend_ready(&self, ready: bool) {
        self.gate_tx.send_modify(|s| {
            s.backend_ready = ready;
        });
    }

    pub fn close_port_sessions(&self, listen_port: u16) {
        if listen_port > 0 {
            self.sessions.cancel_port(listen_port);
        }
    }

    async fn handle_client(&self, slot: Arc<PortSlotState>, mut client: TcpStream) {
        let _ = client.set_nodelay(true);
        if !self.gate_tx.borrow().running || !slot.active.load(Ordering::Acquire) {
            return;
        }
        let (sess_id, mut cancel_rx) = self.sessions.register(slot.listen_port);
        let _guard = SessionGuard {
            registry: Arc::clone(&self.sessions),
            id: sess_id,
        };

        let mut gate_rx = self.gate_tx.subscribe();
        if gate_rx.borrow().vpn_active {
            let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            loop {
                let st = *gate_rx.borrow();
                if !st.running || !slot.active.load(Ordering::Acquire) {
                    return;
                }
                if !st.vpn_active {
                    break;
                }
                if st.backend_ready {
                    self.handle_vpn_backend(&slot, &mut client, &mut cancel_rx)
                        .await;
                    return;
                }
                tokio::select! {
                    _ = &mut cancel_rx => return,
                    res = tokio::time::timeout_at(wait_deadline, gate_rx.changed()) => {
                        match res {
                            Ok(Ok(())) => continue,
                            _ => return,
                        }
                    }
                }
            }
        }

        if slot.strict_vpn_only.load(Ordering::Acquire) {
            return;
        }

        if slot.is_socks.load(Ordering::Acquire) {
            self.handle_direct_socks5(&slot, &mut client, &mut cancel_rx)
                .await;
        } else {
            self.handle_direct_http(&slot, &mut client, &mut cancel_rx)
                .await;
        }
    }

    async fn handle_vpn_backend(
        &self,
        slot: &PortSlotState,
        client: &mut TcpStream,
        cancel_rx: &mut oneshot::Receiver<()>,
    ) {
        let bp = slot.backend_port.load(Ordering::Acquire);
        let mut backend = None;
        for _ in 0..5 {
            let st = *self.gate_tx.borrow();
            if !st.running || !slot.active.load(Ordering::Acquire) || !st.vpn_active {
                return;
            }
            match TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, bp))).await {
                Ok(b) => {
                    let _ = b.set_nodelay(true);
                    backend = Some(b);
                    break;
                }
                Err(_) => {
                    tokio::select! {
                        _ = &mut *cancel_rx => return,
                        _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                    }
                }
            }
        }
        let Some(mut backend) = backend else {
            return;
        };

        let st = *self.gate_tx.borrow();
        if !st.running
            || !slot.active.load(Ordering::Acquire)
            || !st.vpn_active
            || !st.backend_ready
        {
            return;
        }

        tokio::select! {
            _ = cancel_rx => {}
            _ = tokio::io::copy_bidirectional(client, &mut backend) => {}
        }
    }

    async fn connect_direct(
        &self,
        host: &str,
        port: u16,
        total_timeout: Duration,
        cancel_rx: &mut oneshot::Receiver<()>,
    ) -> Option<TcpStream> {
        let clean_host = host.trim().trim_start_matches('[').trim_end_matches(']');
        if clean_host.is_empty() || port == 0 {
            return None;
        }
        let started = Instant::now();
        let mut candidates: Vec<SocketAddr> = Vec::new();
        if let Ok(ip) = clean_host.parse::<IpAddr>() {
            candidates.push(SocketAddr::new(ip, port));
        } else {
            let rem = total_timeout.checked_sub(started.elapsed())?;
            let lookup_fut = tokio::net::lookup_host((clean_host, port));
            let resolved = tokio::select! {
                _ = &mut *cancel_rx => return None,
                r = tokio::time::timeout(rem, lookup_fut) => r.ok()?.ok()?,
            };
            let all: Vec<SocketAddr> = resolved.collect();
            for addr in all.iter().filter(|a| a.is_ipv4()).take(4) {
                candidates.push(*addr);
            }
            for addr in all.iter().filter(|a| a.is_ipv6()) {
                if candidates.len() >= 4 {
                    break;
                }
                candidates.push(*addr);
            }
        }
        if candidates.is_empty() {
            return None;
        }

        for (idx, addr) in candidates.iter().enumerate() {
            let st = *self.gate_tx.borrow();
            if !st.running || st.vpn_active {
                return None;
            }
            let Some(rem) = total_timeout.checked_sub(started.elapsed()) else {
                break;
            };
            let budget = if candidates.len() > 1 && idx + 1 < candidates.len() {
                rem.min(Duration::from_millis(3500))
            } else {
                rem
            };
            let dial = tokio::select! {
                _ = &mut *cancel_rx => return None,
                r = tokio::time::timeout(budget, TcpStream::connect(addr)) => r,
            };
            if let Ok(Ok(stream)) = dial {
                let st2 = *self.gate_tx.borrow();
                if !st2.running || st2.vpn_active {
                    return None;
                }
                let _ = stream.set_nodelay(true);
                return Some(stream);
            }
        }
        None
    }

    async fn handle_direct_socks5(
        &self,
        slot: &PortSlotState,
        client: &mut TcpStream,
        cancel_rx: &mut oneshot::Receiver<()>,
    ) {
        let mut hdr2 = [0u8; 2];
        if read_exact_timeout(client, &mut hdr2, Duration::from_secs(15), cancel_rx)
            .await
            .is_err()
            || hdr2[0] != 0x05
            || hdr2[1] == 0
        {
            return;
        }
        let mut methods = vec![0u8; hdr2[1] as usize];
        if read_exact_timeout(client, &mut methods, Duration::from_secs(15), cancel_rx)
            .await
            .is_err()
        {
            return;
        }
        if client.write_all(&[0x05, 0x00]).await.is_err() {
            return;
        }

        let mut req = [0u8; 4];
        if read_exact_timeout(client, &mut req, Duration::from_secs(15), cancel_rx)
            .await
            .is_err()
            || req[0] != 0x05
        {
            return;
        }
        let cmd = req[1];
        let atyp = req[3];

        let dest_host = match atyp {
            0x01 => {
                let mut b = [0u8; 4];
                if read_exact_timeout(client, &mut b, Duration::from_secs(15), cancel_rx)
                    .await
                    .is_err()
                {
                    return;
                }
                Ipv4Addr::from(b).to_string()
            }
            0x03 => {
                let mut len = [0u8; 1];
                if read_exact_timeout(client, &mut len, Duration::from_secs(15), cancel_rx)
                    .await
                    .is_err()
                    || len[0] == 0
                {
                    return;
                }
                let mut dom = vec![0u8; len[0] as usize];
                if read_exact_timeout(client, &mut dom, Duration::from_secs(15), cancel_rx)
                    .await
                    .is_err()
                {
                    return;
                }
                String::from_utf8_lossy(&dom).into_owned()
            }
            0x04 => {
                let mut b = [0u8; 16];
                if read_exact_timeout(client, &mut b, Duration::from_secs(15), cancel_rx)
                    .await
                    .is_err()
                {
                    return;
                }
                Ipv6Addr::from(b).to_string()
            }
            _ => {
                let _ = client
                    .write_all(&[0x05, 0x08, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                    .await;
                return;
            }
        };

        let mut port_buf = [0u8; 2];
        if read_exact_timeout(client, &mut port_buf, Duration::from_secs(15), cancel_rx)
            .await
            .is_err()
        {
            return;
        }
        let dest_port = u16::from_be_bytes(port_buf);

        if cmd != 0x01 {
            let _ = client
                .write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return;
        }

        let Some(mut remote) = self
            .connect_direct(&dest_host, dest_port, Duration::from_secs(10), cancel_rx)
            .await
        else {
            let _ = client
                .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return;
        };

        let st = *self.gate_tx.borrow();
        if !st.running || !slot.active.load(Ordering::Acquire) || st.vpn_active {
            let _ = client
                .write_all(&[0x05, 0x01, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return;
        }

        if client
            .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await
            .is_err()
        {
            return;
        }

        tokio::select! {
            _ = cancel_rx => {}
            _ = tokio::io::copy_bidirectional(client, &mut remote) => {}
        }
    }

    async fn handle_direct_http(
        &self,
        slot: &PortSlotState,
        client: &mut TcpStream,
        cancel_rx: &mut oneshot::Receiver<()>,
    ) {
        let mut buf = vec![0u8; 65536];
        let mut total_read = 0usize;
        let mut hdr_end: Option<usize> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

        while total_read < buf.len() {
            let n = tokio::select! {
                _ = &mut *cancel_rx => return,
                r = tokio::time::timeout_at(deadline, client.read(&mut buf[total_read..])) => match r {
                    Ok(Ok(0)) | Err(_) => return,
                    Ok(Ok(n)) => n,
                    Ok(Err(_)) => return,
                }
            };
            total_read += n;
            if let Some(pos) = find_header_end(&buf[..total_read]) {
                hdr_end = Some(pos);
                break;
            }
        }
        let Some(hdr_end) = hdr_end else {
            return;
        };
        if hdr_end <= 4 {
            return;
        }

        let raw_hdr = String::from_utf8_lossy(&buf[..hdr_end - 4]);
        let lines: Vec<&str> = raw_hdr.split("\r\n").collect();
        if lines.is_empty() {
            return;
        }
        let req_parts: Vec<&str> = lines[0].split_whitespace().collect();
        if req_parts.len() < 2 {
            send_http_proxy_error(client, "HTTP/1.1 400 Bad Request").await;
            return;
        }
        let method = req_parts[0];
        let target = req_parts[1];
        let http_ver = if req_parts
            .get(2)
            .is_some_and(|v| v.to_ascii_uppercase().starts_with("HTTP/1.0"))
        {
            "HTTP/1.0"
        } else {
            "HTTP/1.1"
        };
        let extra = &buf[hdr_end..total_read];

        if method.eq_ignore_ascii_case("CONNECT") {
            let Some((dest_host, dest_port)) = parse_host_port(target, 443) else {
                send_http_proxy_error(client, "HTTP/1.1 400 Bad Request").await;
                return;
            };
            let Some(mut remote) = self
                .connect_direct(&dest_host, dest_port, Duration::from_secs(10), cancel_rx)
                .await
            else {
                send_http_proxy_error(client, "HTTP/1.1 502 Bad Gateway").await;
                return;
            };
            let st = *self.gate_tx.borrow();
            if !st.running || !slot.active.load(Ordering::Acquire) || st.vpn_active {
                return;
            }
            if client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .is_err()
            {
                return;
            }
            if !extra.is_empty() && remote.write_all(extra).await.is_err() {
                return;
            }
            tokio::select! {
                _ = cancel_rx => {}
                _ = tokio::io::copy_bidirectional(client, &mut remote) => {}
            }
            return;
        }

        if target.to_ascii_lowercase().starts_with("https://") {
            send_http_proxy_error(client, "HTTP/1.1 501 Not Implemented").await;
            return;
        }

        let mut host_hdr: Option<&str> = None;
        let mut has_upgrade = false;
        for &ln in &lines[1..] {
            if let Some((k, v)) = ln.split_once(':') {
                if k.trim().eq_ignore_ascii_case("Host") {
                    host_hdr = Some(v.trim());
                } else if k.trim().eq_ignore_ascii_case("Upgrade") {
                    has_upgrade = true;
                }
            }
        }

        let (http_host, http_port, path_and_query) =
            if let Some(rest) = strip_http_scheme_ci(target) {
                let (authority, pq) = match rest.find('/') {
                    Some(idx) => (&rest[..idx], &rest[idx..]),
                    None => (rest, "/"),
                };
                let Some((h, p)) = parse_host_port(authority, 80) else {
                    send_http_proxy_error(client, "HTTP/1.1 400 Bad Request").await;
                    return;
                };
                (h, p, pq.to_string())
            } else if let Some((h, p)) = host_hdr.and_then(|h| parse_host_port(h, 80)) {
                (h, p, target.to_string())
            } else {
                send_http_proxy_error(client, "HTTP/1.1 400 Bad Request").await;
                return;
            };

        let Some(mut remote) = self
            .connect_direct(&http_host, http_port, Duration::from_secs(10), cancel_rx)
            .await
        else {
            send_http_proxy_error(client, "HTTP/1.1 502 Bad Gateway").await;
            return;
        };

        let mut forward = format!("{method} {path_and_query} {http_ver}\r\n");
        let mut saw_host = false;
        for &ln in &lines[1..] {
            if ln.is_empty() {
                continue;
            }
            let low = ln.to_ascii_lowercase();
            if low.starts_with("proxy-connection:") {
                continue;
            }
            if !has_upgrade && low.starts_with("connection:") {
                continue;
            }
            if low.starts_with("host:") {
                saw_host = true;
            }
            forward.push_str(ln);
            forward.push_str("\r\n");
        }
        if !saw_host {
            let host_fmt = if http_host.contains(':') {
                format!("[{http_host}]")
            } else {
                http_host.clone()
            };
            if http_port == 80 {
                forward.push_str(&format!("Host: {host_fmt}\r\n"));
            } else {
                forward.push_str(&format!("Host: {host_fmt}:{http_port}\r\n"));
            }
        }
        if !has_upgrade {
            forward.push_str("Connection: close\r\n");
        }
        forward.push_str("\r\n");

        let st = *self.gate_tx.borrow();
        if !st.running || !slot.active.load(Ordering::Acquire) || st.vpn_active {
            return;
        }
        if remote.write_all(forward.as_bytes()).await.is_err() {
            return;
        }
        if !extra.is_empty() && remote.write_all(extra).await.is_err() {
            return;
        }

        tokio::select! {
            _ = cancel_rx => {}
            _ = tokio::io::copy_bidirectional(client, &mut remote) => {}
        }
    }
}

async fn read_exact_timeout(
    stream: &mut TcpStream,
    buf: &mut [u8],
    timeout: Duration,
    cancel_rx: &mut oneshot::Receiver<()>,
) -> io::Result<()> {
    tokio::select! {
        _ = cancel_rx => Err(io::Error::new(io::ErrorKind::Interrupted, "session cancelled")),
        res = tokio::time::timeout(timeout, stream.read_exact(buf)) => res
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "read timeout"))?
            .map(|_| ()),
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|idx| idx + 4)
}

fn strip_http_scheme_ci(target: &str) -> Option<&str> {
    if target.len() >= 7 && target[..7].eq_ignore_ascii_case("http://") {
        Some(&target[7..])
    } else {
        None
    }
}

fn parse_host_port(input: &str, default_port: u16) -> Option<(String, u16)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('[') {
        let rb = rest.find(']')?;
        if rb == 0 {
            return None;
        }
        let host = rest[..rb].to_string();
        let after = &rest[rb + 1..];
        let port = if after.is_empty() {
            default_port
        } else {
            let p_str = after.strip_prefix(':')?;
            let p: u16 = p_str.parse().ok()?;
            if p == 0 {
                return None;
            }
            p
        };
        return Some((host, port));
    }
    if let Some((h, p_str)) = s.rsplit_once(':') {
        if !h.contains(':') && !h.is_empty() {
            let p: u16 = p_str.parse().ok()?;
            if p == 0 {
                return None;
            }
            return Some((h.to_string(), p));
        }
    }
    Some((s.to_string(), default_port))
}

async fn send_http_proxy_error(client: &mut TcpStream, status_line: &str) {
    let msg = format!("{status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = client.write_all(msg.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn http_shield_waits_on_recovery_gate_then_forwards() {
        let backend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_port = backend.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = backend.accept().await {
                let mut b = [0u8; 4];
                if s.read_exact(&mut b).await.is_ok() {
                    let _ = s.write_all(b"PONG").await;
                }
            }
        });

        let shield = HttpProxyShield::new(0, backend_port);
        shield.start(0, backend_port).await.unwrap();
        let lp = shield.listen_port();
        shield.set_vpn_active(true);
        shield.begin_recovery();

        let shield_wake = Arc::clone(&shield);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            shield_wake.set_backend_ready(true);
        });

        let mut client = TcpStream::connect(("127.0.0.1", lp)).await.unwrap();
        client.write_all(b"PING").await.unwrap();
        let mut resp = [0u8; 4];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"PONG");
        shield.stop();
    }

    #[tokio::test]
    async fn app_shield_strict_vpn_rejects_when_off_and_direct_socks5_works() {
        let echo = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = echo.accept().await {
                let mut b = [0u8; 5];
                if s.read_exact(&mut b).await.is_ok() {
                    let _ = s.write_all(&b).await;
                }
            }
        });

        // Pick two free ports
        let p1 = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let p2 = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let shield = AppProxyShield::new();
        let cnt = shield
            .sync_ports(&[
                AppShieldPortSpec {
                    listen_port: p1,
                    backend_port: 29991,
                    is_socks: true,
                    strict_vpn_only: false,
                },
                AppShieldPortSpec {
                    listen_port: p2,
                    backend_port: 29992,
                    is_socks: true,
                    strict_vpn_only: true,
                },
            ])
            .await;
        assert_eq!(cnt, 2);

        // Strict VPN-only port must close immediately when VPN is off
        let mut strict_c = TcpStream::connect(("127.0.0.1", p2)).await.unwrap();
        let mut tmp = [0u8; 1];
        let n = strict_c.read(&mut tmp).await.unwrap();
        assert_eq!(n, 0);

        // Direct SOCKS5 port should connect to local echo server when VPN is off
        let mut socks = TcpStream::connect(("127.0.0.1", p1)).await.unwrap();
        socks.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut greet = [0u8; 2];
        socks.read_exact(&mut greet).await.unwrap();
        assert_eq!(greet, [0x05, 0x00]);

        let port_be = echo_port.to_be_bytes();
        socks
            .write_all(&[0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1, port_be[0], port_be[1]])
            .await
            .unwrap();
        let mut rep = [0u8; 10];
        socks.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep[1], 0x00);

        socks.write_all(b"HELLO").await.unwrap();
        let mut echoed = [0u8; 5];
        socks.read_exact(&mut echoed).await.unwrap();
        assert_eq!(&echoed, b"HELLO");

        shield.stop();
    }

    #[tokio::test]
    async fn app_shield_cancels_idle_direct_socks5_and_http_clients_immediately() {
        let p_socks = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let p_http = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let shield = AppProxyShield::new();
        assert_eq!(
            shield
                .sync_ports(&[
                    AppShieldPortSpec {
                        listen_port: p_socks,
                        backend_port: 29993,
                        is_socks: true,
                        strict_vpn_only: false,
                    },
                    AppShieldPortSpec {
                        listen_port: p_http,
                        backend_port: 29994,
                        is_socks: false,
                        strict_vpn_only: false,
                    },
                ])
                .await,
            2
        );

        let mut idle_socks = TcpStream::connect(("127.0.0.1", p_socks)).await.unwrap();
        let mut idle_http = TcpStream::connect(("127.0.0.1", p_http)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(shield.active_session_count(), 2);

        // Close port sessions: idle pre-connected clients MUST terminate immediately, not after 15s
        shield.close_port_sessions(p_socks);
        shield.close_port_sessions(p_http);

        let mut b1 = [0u8; 4];
        let mut b2 = [0u8; 4];
        let n1 = tokio::time::timeout(Duration::from_millis(500), idle_socks.read(&mut b1))
            .await
            .expect("idle SOCKS5 client must close immediately on cancel")
            .unwrap_or(0);
        let n2 = tokio::time::timeout(Duration::from_millis(500), idle_http.read(&mut b2))
            .await
            .expect("idle HTTP client must close immediately on cancel")
            .unwrap_or(0);
        assert_eq!(n1, 0);
        assert_eq!(n2, 0);

        shield.stop();
    }
}
