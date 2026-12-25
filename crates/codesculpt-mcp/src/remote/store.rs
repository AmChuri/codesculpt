//! In-memory state of the remote server: sessions (one scene each, idle TTL, LRU eviction),
//! short-lived download links, one-time upload links and per-IP rate buckets.

use super::config::Config;
use codesculpt_core::Scene;
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Lock a mutex even if a panicking thread poisoned it: every value here stays usable.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Files every session can `load()` without uploading: the playground examples' inputs.
const BUILTIN_FILES: &[(&str, &[u8])] = &[
    ("flower.png", include_bytes!("../../../../examples/playground/flower.png")),
    ("mandala.svg", include_bytes!("../../../../examples/playground/mandala.svg")),
];

pub(crate) const BUILTIN_NAMES: &str = "flower.png, mandala.svg";

/// Files one session may upload.
pub(crate) const MAX_UPLOAD_FILES: usize = 16;

/// A scene for a remote session: no disk access, only built-in and uploaded files.
pub(crate) fn fresh_scene(cfg: &Config, uploads: &BTreeMap<String, Vec<u8>>) -> Box<Scene> {
    let mut scene = Box::new(Scene::new());
    scene.allow_fs_import = false;
    scene.terse = cfg.terse;
    for (name, bytes) in BUILTIN_FILES {
        scene.insert_asset(*name, bytes.to_vec());
    }
    for (name, bytes) in uploads {
        scene.insert_asset(name.clone(), bytes.clone());
    }
    scene
}

/// Why a session id no longer works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    Expired,
    Evicted,
    Deleted,
    Unknown,
}

pub(crate) struct Inner {
    /// `None` while a call runs with it.
    scene: Option<Box<Scene>>,
    busy: bool,
    /// Bumped by every checkout, cut-off and end: a call gives its scene back only if no one
    /// has moved on since it took it.
    generation: u64,
    ended: Option<Ended>,
    uploads: BTreeMap<String, Vec<u8>>,
}

pub(crate) struct Session {
    pub id: String,
    last_used: Mutex<Instant>,
    inner: Mutex<Inner>,
    cond: Condvar,
}

impl Session {
    pub(crate) fn new(id: String, cfg: &Config) -> Self {
        let uploads = BTreeMap::new();
        Session {
            id,
            last_used: Mutex::new(Instant::now()),
            inner: Mutex::new(Inner {
                scene: Some(fresh_scene(cfg, &uploads)),
                busy: false,
                generation: 0,
                ended: None,
                uploads,
            }),
            cond: Condvar::new(),
        }
    }

    pub(crate) fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    fn idle_for(&self, now: Instant) -> Duration {
        now.saturating_duration_since(*lock(&self.last_used))
    }

    fn busy(&self) -> bool {
        lock(&self.inner).busy
    }

    /// Wait (up to `wait`) until no other call runs in this session, then take its scene.
    pub(crate) fn checkout(&self, cfg: &Config, wait: Duration) -> Result<(Box<Scene>, u64), String> {
        let deadline = Instant::now() + wait;
        let mut inner = lock(&self.inner);
        loop {
            if let Some(why) = inner.ended {
                return Err(ended_text(why, cfg));
            }
            if !inner.busy {
                let scene = inner.scene.take().unwrap_or_else(|| fresh_scene(cfg, &inner.uploads));
                inner.busy = true;
                inner.generation += 1;
                return Ok((scene, inner.generation));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("ERR: another call in this session is still running; retry when it has finished".into());
            }
            inner = self
                .cond
                .wait_timeout(inner, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// Give the scene back after a call. A call that was cut off (or a session that ended)
    /// has moved on: then the scene is dropped.
    pub(crate) fn checkin(&self, scene: Box<Scene>, generation: u64) {
        let stale = {
            let mut inner = lock(&self.inner);
            if inner.generation == generation && inner.ended.is_none() {
                inner.scene = Some(scene);
                inner.busy = false;
                None
            } else {
                Some(scene)
            }
        };
        self.cond.notify_all();
        drop(stale); // a big scene is freed outside the lock
    }

    /// A call ran past the limit: the session goes on with a fresh scene (uploads kept), and
    /// the scene the call still holds is dropped when it ends. False if the session moved on.
    pub(crate) fn cut_off(&self, cfg: &Config, generation: u64) -> bool {
        let done = {
            let mut inner = lock(&self.inner);
            if inner.generation != generation {
                false
            } else {
                inner.generation += 1;
                inner.busy = false;
                if inner.ended.is_none() {
                    inner.scene = Some(fresh_scene(cfg, &inner.uploads));
                }
                true
            }
        };
        self.cond.notify_all();
        self.touch();
        done
    }

    /// End the session: waiting calls fail, a running call's scene is dropped when it ends.
    pub(crate) fn end(&self, why: Ended) {
        let old = {
            let mut inner = lock(&self.inner);
            inner.ended = Some(why);
            inner.generation += 1;
            inner.busy = false;
            inner.uploads.clear();
            inner.scene.take()
        };
        self.cond.notify_all();
        drop(old);
    }

    /// Add an uploaded file for `load()` (waits for a running call to finish first).
    pub(crate) fn add_upload(&self, cfg: &Config, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let deadline = Instant::now() + cfg.call_timeout;
        let mut inner = lock(&self.inner);
        loop {
            if let Some(why) = inner.ended {
                return Err(ended_text(why, cfg));
            }
            if !inner.busy {
                break;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("ERR: a call in this session is still running; upload again when it has finished".into());
            }
            inner = self
                .cond
                .wait_timeout(inner, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        let replacing = inner.uploads.get(name).map_or(0, Vec::len);
        if replacing == 0 && inner.uploads.len() >= MAX_UPLOAD_FILES {
            return Err(format!("ERR: a session holds at most {MAX_UPLOAD_FILES} uploaded files"));
        }
        let total: usize = inner.uploads.values().map(Vec::len).sum::<usize>() - replacing + bytes.len();
        let cap = cfg.max_upload.saturating_mul(2);
        if total > cap {
            return Err(format!(
                "ERR: uploads in this session would total {}, over the {} limit",
                human_bytes(total),
                human_bytes(cap)
            ));
        }
        if let Some(scene) = inner.scene.as_mut() {
            scene.insert_asset(name.to_string(), bytes.clone());
        }
        inner.uploads.insert(name.to_string(), bytes);
        drop(inner);
        self.touch();
        Ok(())
    }
}

pub(crate) fn ended_text(why: Ended, cfg: &Config) -> String {
    match why {
        Ended::Expired => format!(
            "Session expired: it was idle for more than {}, so its scene is gone. Start a new session (initialize) and run your script again.",
            human_duration(cfg.session_ttl)
        ),
        Ended::Evicted => "Session ended: the server was at its session limit and this session was the least recently used. Start a new session (initialize) and run your script again.".into(),
        Ended::Deleted => "Session was ended by its client (DELETE). Start a new session (initialize).".into(),
        Ended::Unknown => "Unknown session id. Start a new session (initialize).".into(),
    }
}

pub(crate) struct Sessions {
    map: HashMap<String, Arc<Session>>,
    /// Ended session ids, so a late request learns why (bounded, kept a day).
    ended: HashMap<String, (Instant, Ended)>,
}

const MAX_TOMBSTONES: usize = 10_000;
const TOMBSTONE_TTL: Duration = Duration::from_secs(24 * 3600);

impl Sessions {
    pub(crate) fn new() -> Self {
        Sessions { map: HashMap::new(), ended: HashMap::new() }
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    fn bury(&mut self, id: String, why: Ended, now: Instant) {
        if self.ended.len() >= MAX_TOMBSTONES {
            self.ended.retain(|_, (t, _)| now.saturating_duration_since(*t) < Duration::from_secs(3600));
            if self.ended.len() >= MAX_TOMBSTONES {
                self.ended.clear();
            }
        }
        self.ended.insert(id, (now, why));
    }

    /// Remove sessions idle longer than the TTL. Returns them so they are ended outside the lock.
    pub(crate) fn sweep(&mut self, ttl: Duration, now: Instant) -> Vec<Arc<Session>> {
        let expired: Vec<String> = self
            .map
            .iter()
            .filter(|(_, s)| s.idle_for(now) > ttl && !s.busy())
            .map(|(id, _)| id.clone())
            .collect();
        self.ended.retain(|_, (t, _)| now.saturating_duration_since(*t) < TOMBSTONE_TTL);
        expired
            .into_iter()
            .filter_map(|id| {
                let s = self.map.remove(&id)?;
                self.bury(id, Ended::Expired, now);
                Some(s)
            })
            .collect()
    }

    /// Add a session, evicting the least recently used idle one when full.
    /// Err: every session is busy. The evicted session (if any) is returned to be ended.
    pub(crate) fn insert(
        &mut self,
        session: Arc<Session>,
        max: usize,
        ttl: Duration,
        now: Instant,
    ) -> Result<Vec<Arc<Session>>, ()> {
        let mut out = self.sweep(ttl, now);
        while self.map.len() >= max {
            let lru = self
                .map
                .iter()
                .filter(|(_, s)| !s.busy())
                .max_by_key(|(_, s)| s.idle_for(now))
                .map(|(id, _)| id.clone());
            let Some(id) = lru else { return Err(()) };
            if let Some(s) = self.map.remove(&id) {
                out.push(s);
            }
            self.bury(id, Ended::Evicted, now);
        }
        self.map.insert(session.id.clone(), session);
        Ok(out)
    }

    /// The live session, or why it is gone. An idle one past the TTL expires here.
    pub(crate) fn get(&mut self, id: &str, ttl: Duration, now: Instant) -> Result<Arc<Session>, (Ended, Option<Arc<Session>>)> {
        if let Some(s) = self.map.get(id) {
            if s.idle_for(now) > ttl && !s.busy() {
                let s = self.map.remove(id);
                self.bury(id.to_string(), Ended::Expired, now);
                return Err((Ended::Expired, s));
            }
            s.touch();
            return Ok(Arc::clone(s));
        }
        Err((self.ended.get(id).map_or(Ended::Unknown, |(_, why)| *why), None))
    }

    pub(crate) fn remove(&mut self, id: &str, why: Ended, now: Instant) -> Option<Arc<Session>> {
        let s = self.map.remove(id)?;
        self.bury(id.to_string(), why, now);
        Some(s)
    }

    /// Memory pressure: drop idle sessions not used for `min_idle` (least recently used first).
    pub(crate) fn shed(&mut self, min_idle: Duration, now: Instant) -> Vec<Arc<Session>> {
        let ids: Vec<String> = self
            .map
            .iter()
            .filter(|(_, s)| s.idle_for(now) >= min_idle && !s.busy())
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter().filter_map(|id| self.remove(&id, Ended::Evicted, now)).collect()
    }
}

pub(crate) struct Download {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
    session: String,
    expires: Instant,
    seq: u64,
}

/// Download links: random ids, a TTL, and a byte budget (oldest links go first).
pub(crate) struct Downloads {
    map: HashMap<String, Download>,
    total: usize,
    seq: u64,
}

impl Downloads {
    pub(crate) fn new() -> Self {
        Downloads { map: HashMap::new(), total: 0, seq: 0 }
    }

    pub(crate) fn sweep(&mut self, now: Instant) {
        let total = &mut self.total;
        self.map.retain(|_, d| {
            let keep = d.expires > now;
            if !keep {
                *total -= d.bytes.len();
            }
            keep
        });
    }

    #[expect(clippy::too_many_arguments, reason = "one call site, plain data")]
    pub(crate) fn insert(
        &mut self,
        id: String,
        name: String,
        mime: &'static str,
        bytes: Vec<u8>,
        session: &str,
        ttl: Duration,
        budget: usize,
        now: Instant,
    ) -> Result<(), String> {
        self.sweep(now);
        if bytes.len() > budget {
            return Err("the server's download store is smaller than this file".into());
        }
        while self.total + bytes.len() > budget {
            let Some(oldest) = self.map.iter().min_by_key(|(_, d)| d.seq).map(|(k, _)| k.clone()) else { break };
            if let Some(d) = self.map.remove(&oldest) {
                self.total -= d.bytes.len();
            }
        }
        self.seq += 1;
        self.total += bytes.len();
        self.map.insert(
            id,
            Download { name, mime, bytes: Arc::from(bytes), session: session.to_string(), expires: now + ttl, seq: self.seq },
        );
        Ok(())
    }

    pub(crate) fn get(&mut self, id: &str, now: Instant) -> Option<(String, &'static str, Arc<[u8]>)> {
        let d = self.map.get(id)?;
        if d.expires <= now {
            self.sweep(now);
            return None;
        }
        Some((d.name.clone(), d.mime, Arc::clone(&d.bytes)))
    }

    /// A deleted session takes its files with it.
    pub(crate) fn remove_session(&mut self, session: &str) {
        let total = &mut self.total;
        self.map.retain(|_, d| {
            let keep = d.session != session;
            if !keep {
                *total -= d.bytes.len();
            }
            keep
        });
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.total = 0;
    }

    pub(crate) fn total(&self) -> usize {
        self.total
    }
}

pub(crate) struct UploadSlot {
    pub session: String,
    pub name: String,
    expires: Instant,
}

pub(crate) const UPLOAD_LINK_TTL: Duration = Duration::from_secs(600);
const MAX_UPLOAD_SLOTS: usize = 10_000;

/// One-time upload links (`PUT /upload/<id>`), each bound to one session and file name.
pub(crate) struct UploadSlots {
    map: HashMap<String, UploadSlot>,
}

impl UploadSlots {
    pub(crate) fn new() -> Self {
        UploadSlots { map: HashMap::new() }
    }

    pub(crate) fn sweep(&mut self, now: Instant) {
        self.map.retain(|_, s| s.expires > now);
    }

    pub(crate) fn insert(&mut self, id: String, session: &str, name: &str, now: Instant) -> Result<(), String> {
        if self.map.len() >= MAX_UPLOAD_SLOTS {
            self.sweep(now);
            if self.map.len() >= MAX_UPLOAD_SLOTS {
                return Err("ERR: too many open upload links on this server; retry later".into());
            }
        }
        self.map.insert(id, UploadSlot { session: session.into(), name: name.into(), expires: now + UPLOAD_LINK_TTL });
        Ok(())
    }

    /// Use a link (once).
    pub(crate) fn take(&mut self, id: &str, now: Instant) -> Option<UploadSlot> {
        self.map.remove(id).filter(|s| s.expires > now)
    }
}

/// Per-IP token buckets: `per_min` requests a minute, bursts up to half of that.
pub(crate) struct RateLimiter {
    buckets: HashMap<IpAddr, (f64, Instant)>,
}

impl RateLimiter {
    pub(crate) fn new() -> Self {
        RateLimiter { buckets: HashMap::new() }
    }

    /// Ok, or Err(seconds to wait).
    pub(crate) fn check(&mut self, ip: IpAddr, per_min: u32, now: Instant) -> Result<(), u64> {
        if per_min == 0 {
            return Ok(());
        }
        let capacity = (f64::from(per_min) / 2.0).max(5.0);
        let refill = f64::from(per_min) / 60.0;
        if self.buckets.len() > 50_000 {
            self.sweep(now);
        }
        let (tokens, last) = self.buckets.entry(ip).or_insert((capacity, now));
        let elapsed = now.saturating_duration_since(*last).as_secs_f64();
        *tokens = (*tokens + elapsed * refill).min(capacity);
        *last = now;
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - *tokens) / refill).ceil().max(1.0) as u64)
        }
    }

    pub(crate) fn sweep(&mut self, now: Instant) {
        self.buckets.retain(|_, (_, last)| now.saturating_duration_since(*last) < Duration::from_secs(600));
    }
}

pub(crate) fn human_bytes(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1 << 20 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1 << 20) as f64)
    }
}

pub(crate) fn human_duration(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 3600.0 && (s / 3600.0).fract() == 0.0 {
        format!("{} h", s / 3600.0)
    } else if s >= 60.0 && (s / 60.0).fract() == 0.0 {
        format!("{} min", s / 60.0)
    } else {
        format!("{} s", (s * 100.0).round() / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg() -> Config {
        let args: Vec<String> = vec!["--http".into()];
        Config::from_args(&args, |_| None).unwrap().unwrap()
    }

    #[test]
    fn sessions_expire_evict_lru_and_remember_why() {
        let cfg = test_cfg();
        let mut s = Sessions::new();
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let a = Arc::new(Session::new("a".into(), &cfg));
        let b = Arc::new(Session::new("b".into(), &cfg));
        assert!(s.insert(Arc::clone(&a), 2, ttl, t0).unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(5));
        assert!(s.insert(Arc::clone(&b), 2, ttl, t0).unwrap().is_empty());
        b.touch();
        // full: the least recently used (a) goes
        let c = Arc::new(Session::new("c".into(), &cfg));
        let gone = s.insert(c, 2, ttl, Instant::now()).unwrap();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].id, "a");
        assert_eq!(s.get("a", ttl, Instant::now()).err().map(|e| e.0), Some(Ended::Evicted));
        assert!(s.get("b", ttl, Instant::now()).is_ok());
        // idle past the TTL
        let later = Instant::now() + Duration::from_secs(61);
        assert_eq!(s.get("b", ttl, later).err().map(|e| e.0), Some(Ended::Expired));
        assert_eq!(s.get("zzz", ttl, later).err().map(|e| e.0), Some(Ended::Unknown));
        assert!(s.remove("c", Ended::Deleted, later).is_some());
        assert_eq!(s.get("c", ttl, later).err().map(|e| e.0), Some(Ended::Deleted));
        // busy sessions are never evicted
        let d = Arc::new(Session::new("d".into(), &cfg));
        let e = Arc::new(Session::new("e".into(), &cfg));
        let mut s = Sessions::new();
        s.insert(Arc::clone(&d), 1, ttl, t0).unwrap();
        let (_scene, _gen) = d.checkout(&cfg, Duration::ZERO).unwrap();
        assert!(s.insert(e, 1, ttl, Instant::now()).is_err());
    }

    #[test]
    fn checkout_checkin_and_cut_off() {
        let cfg = test_cfg();
        let s = Session::new("x".into(), &cfg);
        let (mut scene, g1) = s.checkout(&cfg, Duration::ZERO).unwrap();
        assert!(scene.assets.contains_key("flower.png") && !scene.allow_fs_import);
        assert!(s.checkout(&cfg, Duration::from_millis(10)).unwrap_err().contains("still running"));
        scene.set_scalar("w", 3.0);
        s.checkin(scene, g1);
        let (scene, g2) = s.checkout(&cfg, Duration::ZERO).unwrap();
        assert_eq!(scene.get_scalar("w"), Some(3.0));
        // cut off: a fresh scene for the next call, the late scene is dropped
        assert!(s.cut_off(&cfg, g2));
        s.checkin(scene, g2);
        let (scene, g3) = s.checkout(&cfg, Duration::ZERO).unwrap();
        assert_eq!(scene.get_scalar("w"), None);
        s.checkin(scene, g3);
        // uploads survive a cut-off, and end() fails later calls
        s.add_upload(&cfg, "a.stl", vec![1, 2, 3]).unwrap();
        let (scene, g4) = s.checkout(&cfg, Duration::ZERO).unwrap();
        assert!(s.cut_off(&cfg, g4));
        drop(scene);
        let (scene, _) = s.checkout(&cfg, Duration::ZERO).unwrap();
        assert_eq!(scene.assets.get("a.stl").map(Vec::len), Some(3));
        s.end(Ended::Deleted);
        assert!(s.checkout(&cfg, Duration::ZERO).unwrap_err().contains("DELETE"));
    }

    #[test]
    fn downloads_expire_and_keep_to_the_budget() {
        let mut d = Downloads::new();
        let now = Instant::now();
        let ttl = Duration::from_secs(10);
        d.insert("1".into(), "a.stl".into(), "model/stl", vec![0; 60], "s1", ttl, 100, now).unwrap();
        d.insert("2".into(), "b.stl".into(), "model/stl", vec![0; 60], "s2", ttl, 100, now).unwrap();
        assert!(d.get("1", now).is_none(), "oldest link makes room");
        assert_eq!(d.get("2", now).map(|x| x.0), Some("b.stl".to_string()));
        assert!(d.get("2", now + ttl).is_none());
        assert_eq!(d.total(), 0);
        assert!(d.insert("3".into(), "c".into(), "x", vec![0; 101], "s", ttl, 100, now).is_err());
        d.insert("4".into(), "d".into(), "x", vec![0; 10], "s9", ttl, 100, now).unwrap();
        d.remove_session("s9");
        assert!(d.get("4", now).is_none() && d.total() == 0);
    }

    #[test]
    fn rate_limiter_bursts_then_refills() {
        let mut r = RateLimiter::new();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        let now = Instant::now();
        for _ in 0..30 {
            assert!(r.check(ip, 60, now).is_ok());
        }
        let wait = r.check(ip, 60, now).unwrap_err();
        assert!(wait >= 1);
        assert!(r.check(ip, 60, now + Duration::from_secs(2)).is_ok());
        assert!(r.check("10.0.0.2".parse().unwrap(), 60, now).is_ok(), "per IP");
        assert!(r.check(ip, 0, now).is_ok(), "0 = off");
    }

    #[test]
    fn upload_links_are_single_use() {
        let mut u = UploadSlots::new();
        let now = Instant::now();
        u.insert("t".into(), "s", "a.stl", now).unwrap();
        assert!(u.take("t", now).is_some());
        assert!(u.take("t", now).is_none());
        u.insert("t2".into(), "s", "a.stl", now).unwrap();
        assert!(u.take("t2", now + UPLOAD_LINK_TTL).is_none());
    }
}
