//! The memory budget for plugin instances.
//!
//! Plugin pools build instances on demand and keep them for reuse. Memory is
//! bounded globally rather than per pool: when the linear memory of every
//! live plugin instance together rises above the budget, idle instances are
//! dropped least recently used first across every plugin, keeping a small
//! warm set per plugin, until it is back under a low watermark, so one check
//! does not evict an instance per return while the sum hovers at the budget.
//! Dropping an instance unmaps its linear memory, which wasmtime never
//! shrinks on its own.
//!
//! The budget counts plugin linear memory only, not the process's resident
//! set: the native heap (request buffers, connections, live-update streams,
//! caches) is not something dropping an instance can give back, so counting
//! it would only make the pools drop and rebuild instances on every call
//! once the native heap alone reached the budget. Each instance's memory is
//! what its store's memory limiter has handed out
//! ([`extism::Plugin::memory_bytes`]); an idle instance is read when the
//! budget checks, a leased one counts what it held when it was leased.
//!
//! An instance that has moved a lot of data is dropped when it returns,
//! warm or not ([`MemoryBudget::recycle_after`]): its allocator's high-water
//! mark ratchets up with the data it handled, so the data it moved stands in
//! for growth the budget would only see once it is idle. Rebuilding costs an
//! instantiation, not a compile: wasmtime caches the compiled module on disk.
//!
//! The automatic budget is a fraction of the memory this process may use,
//! read from local files only: the cgroup v2 limit of the process's cgroup or
//! the nearest parent that sets one, else the cgroup v1 hierarchical limit,
//! else the machine's `MemTotal`. The fraction leaves the rest to the native
//! heap. The last case is a shared box (the single-host compose runs the
//! database, the queue and a worker beside the server), so it takes a
//! smaller fraction.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use parking_lot::Mutex;

/// Idle instances each plugin keeps however tight memory is, so a quiet
/// plugin answers its next call without building an instance.
pub const WARM_PER_PLUGIN: usize = 1;

/// Share of a cgroup memory limit plugin instances may fill; the other half
/// is the native heap's.
const CGROUP_FRACTION: (u64, u64) = (1, 2);
/// Share of the machine's memory plugin instances may fill when no cgroup
/// limits this process.
const HOST_FRACTION: (u64, u64) = (1, 8);
/// Ceiling on one instance's linear memory, whatever the budget: a runaway
/// trap, far above a legitimate working set.
const INSTANCE_MEMORY_CEILING: u64 = 1536 << 20;
/// Least time between two budget checks.
const CHECK_INTERVAL_MS: u64 = 50;
/// Trimming stops once plugin memory is back under this share of the
/// budget.
const LOW_WATERMARK: (u64, u64) = (9, 10);
/// Calls an instance serves before it may be recycled, so recycling never
/// becomes a rebuild per call.
pub const RECYCLE_MIN_CALLS: usize = 4;

/// A pool the budget may trim. Implemented by the instance pool.
pub(crate) trait Trimmable: Send + Sync {
    /// The idle stamp of the least recently used instance the pool would
    /// drop, if it holds more idle instances than its warm set.
    fn oldest_spare(&self) -> Option<u64>;
    /// Drop that instance. Returns whether one was dropped.
    fn drop_oldest_spare(&self) -> bool;
    /// Linear memory of the pool's live instances, leased and idle.
    fn memory_bytes(&self) -> u64;
}

pub struct MemoryBudget {
    limit: u64,
    pools: Mutex<Vec<Weak<dyn Trimmable>>>,
    /// Logical clock for idle stamps, so recency compares across pools.
    clock: AtomicU64,
    last_check_ms: AtomicU64,
    started: Instant,
}

impl MemoryBudget {
    pub fn new(limit: u64) -> Arc<Self> {
        Arc::new(Self {
            limit,
            pools: Mutex::new(Vec::new()),
            clock: AtomicU64::new(0),
            last_check_ms: AtomicU64::new(0),
            started: Instant::now(),
        })
    }

    /// `configured` bytes, or the automatic budget.
    pub fn for_this_host(configured: Option<u64>) -> Arc<Self> {
        Self::new(configured.unwrap_or_else(|| automatic_budget(Path::new("/"))))
    }

    /// Linear memory of every live instance of every pool.
    pub fn memory_bytes(&self) -> u64 {
        self.live_pools().iter().map(|p| p.memory_bytes()).sum()
    }

    fn live_pools(&self) -> Vec<Arc<dyn Trimmable>> {
        let mut pools = self.pools.lock();
        pools.retain(|p| p.strong_count() > 0);
        pools.iter().filter_map(Weak::upgrade).collect()
    }

    /// Bytes of call input and output an instance may move before it is
    /// recycled: a 64th of the budget, between 32 MiB and 512 MiB.
    pub fn recycle_after(&self) -> u64 {
        (self.limit / 64).clamp(32 << 20, 512 << 20)
    }

    /// The per-instance linear memory cap, in 64 KiB pages.
    pub fn instance_memory_pages(&self) -> u32 {
        let bytes = (self.limit / 2).clamp(64 << 20, INSTANCE_MEMORY_CEILING);
        u32::try_from(bytes >> 16).unwrap_or(u32::MAX)
    }

    pub(crate) fn register(&self, pool: Weak<dyn Trimmable>) {
        let mut pools = self.pools.lock();
        pools.retain(|p| p.strong_count() > 0);
        pools.push(pool);
    }

    pub(crate) fn stamp(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    /// Called whenever an instance goes idle. Checks plugin memory at most
    /// every [`CHECK_INTERVAL_MS`] and trims while it is over budget.
    pub(crate) fn after_return(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        let last = self.last_check_ms.load(Ordering::Relaxed);
        if now.saturating_sub(last) < CHECK_INTERVAL_MS
            || self
                .last_check_ms
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        self.trim();
    }

    /// Once plugin memory is over the budget, drop idle instances, globally
    /// least recently used first, until it is under the low watermark or
    /// only warm sets are left. Returns how many were dropped.
    pub fn trim(&self) -> usize {
        if self.memory_bytes() <= self.limit {
            return 0;
        }
        let low = self.limit / LOW_WATERMARK.1 * LOW_WATERMARK.0;
        let mut dropped = 0;
        loop {
            let pools = self.live_pools();
            if pools.iter().map(|p| p.memory_bytes()).sum::<u64>() <= low {
                break;
            }
            let Some(oldest) = pools
                .iter()
                .filter_map(|p| p.oldest_spare().map(|stamp| (stamp, p)))
                .min_by_key(|(stamp, _)| *stamp)
            else {
                break;
            };
            if oldest.1.drop_oldest_spare() {
                dropped += 1;
            }
        }
        dropped
    }
}

/// Resident set of this process, from `VmRSS` in `/proc/self/status`, which
/// the kernel gives in KiB whatever the page size, for reporting beside
/// plugin memory. 0 when unreadable.
pub fn resident_set_bytes() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| vm_rss_bytes(&status))
        .unwrap_or(0)
}

/// The `VmRSS` line of a `/proc/<pid>/status`, in bytes.
fn vm_rss_bytes(status: &str) -> Option<u64> {
    let kib: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kib * 1024)
}

/// The automatic budget for a filesystem rooted at `root` (`/` outside
/// tests).
pub(crate) fn automatic_budget(root: &Path) -> u64 {
    let fraction = |bytes: u64, (num, den): (u64, u64)| bytes / den * num;
    if let Some(limit) = cgroup_limit(root) {
        return fraction(limit, CGROUP_FRACTION);
    }
    fraction(mem_total(root).unwrap_or(4 << 30), HOST_FRACTION)
}

/// The memory limit of this process's cgroup: v2 (`memory.max` of its
/// cgroup, else of the nearest parent that sets one), then v1
/// (`hierarchical_memory_limit` of its memory cgroup).
fn cgroup_limit(root: &Path) -> Option<u64> {
    let membership = std::fs::read_to_string(root.join("proc/self/cgroup")).ok()?;
    if let Some(path) = membership.lines().find_map(|l| l.strip_prefix("0::")) {
        let base = root.join("sys/fs/cgroup");
        let mut dir = base.join(path.trim_start_matches('/'));
        loop {
            if let Ok(max) = std::fs::read_to_string(dir.join("memory.max"))
                && let Ok(limit) = max.trim().parse::<u64>()
            {
                return Some(limit);
            }
            if dir == base || !dir.pop() || !dir.starts_with(&base) {
                break;
            }
        }
    }
    let stat = v1_memory_stat(root, &membership)?;
    let limit = stat
        .lines()
        .find_map(|l| l.strip_prefix("hierarchical_memory_limit "))?
        .trim()
        .parse::<u64>()
        .ok()?;
    // v1 reports "no limit" as a huge page-aligned number.
    (limit < 1 << 60).then_some(limit)
}

/// `memory.stat` of this process's v1 memory cgroup. The membership line
/// (`<id>:<controllers>:<path>`) names the cgroup's path in the hierarchy; a
/// container that sees only its own cgroup has it mounted at the hierarchy
/// root instead, so the root is the fallback.
fn v1_memory_stat(root: &Path, membership: &str) -> Option<String> {
    let path = membership.lines().find_map(|line| {
        let mut fields = line.splitn(3, ':');
        let (_, controllers, path) = (fields.next()?, fields.next()?, fields.next()?);
        controllers
            .split(',')
            .any(|c| c == "memory")
            .then_some(path)
    })?;
    let mount = root.join("sys/fs/cgroup/memory");
    let own = mount.join(path.trim_start_matches('/')).join("memory.stat");
    std::fs::read_to_string(own)
        .or_else(|_| std::fs::read_to_string(mount.join("memory.stat")))
        .ok()
}

fn mem_total(root: &Path) -> Option<u64> {
    let meminfo = std::fs::read_to_string(root.join("proc/meminfo")).ok()?;
    let kib: u64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kib * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, path: &str, content: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    const GIB: u64 = 1 << 30;

    #[test]
    fn a_cgroup_v2_limit_sets_the_budget() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "proc/self/cgroup", "0::/system.slice/server\n");
        write(
            root.path(),
            "sys/fs/cgroup/system.slice/server/memory.max",
            &format!("{}\n", 8 * GIB),
        );
        assert_eq!(automatic_budget(root.path()), 4 * GIB);
    }

    #[test]
    fn an_unlimited_cgroup_v2_takes_the_nearest_limited_parent() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "proc/self/cgroup", "0::/pod/server\n");
        write(root.path(), "sys/fs/cgroup/pod/server/memory.max", "max\n");
        write(
            root.path(),
            "sys/fs/cgroup/pod/memory.max",
            &format!("{}\n", 4 * GIB),
        );
        assert_eq!(automatic_budget(root.path()), 2 * GIB);
    }

    #[test]
    fn cgroup_v1_uses_the_hierarchical_limit_of_the_process_cgroup() {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "proc/self/cgroup",
            "5:cpu,cpuacct:/system.slice/server\n4:memory:/system.slice/server\n",
        );
        // The hierarchy root is unlimited; the process's own cgroup is not.
        write(
            root.path(),
            "sys/fs/cgroup/memory/memory.stat",
            &format!("cache 0\nhierarchical_memory_limit {}\n", u64::MAX / 2),
        );
        write(
            root.path(),
            "sys/fs/cgroup/memory/system.slice/server/memory.stat",
            &format!("cache 0\nhierarchical_memory_limit {}\n", 2 * GIB),
        );
        assert_eq!(automatic_budget(root.path()), GIB);
    }

    #[test]
    fn a_v1_container_seeing_only_its_cgroup_reads_the_hierarchy_root() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "proc/self/cgroup", "4:memory:/docker/abc\n");
        write(
            root.path(),
            "sys/fs/cgroup/memory/memory.stat",
            &format!("cache 0\nhierarchical_memory_limit {}\n", 2 * GIB),
        );
        assert_eq!(automatic_budget(root.path()), GIB);
    }

    #[test]
    fn without_a_cgroup_limit_the_budget_is_a_share_of_the_machine() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "proc/self/cgroup", "0::/\n");
        write(root.path(), "sys/fs/cgroup/memory.max", "max\n");
        write(
            root.path(),
            "proc/meminfo",
            "MemTotal:       16777216 kB\nMemFree: 1 kB\n",
        );
        assert_eq!(automatic_budget(root.path()), 2 * GIB);
    }

    #[test]
    fn the_resident_set_of_this_process_is_readable() {
        assert!(resident_set_bytes() > 0);
    }

    #[test]
    fn the_resident_set_is_read_in_kib_whatever_the_page_size() {
        let status = "Name:\tserver\nVmHWM:\t  9000 kB\nVmRSS:\t  8192 kB\nRssAnon:\t 100 kB\n";
        assert_eq!(vm_rss_bytes(status), Some(8192 * 1024));
        assert_eq!(vm_rss_bytes("Name:\tserver\n"), None);
    }

    /// A pool stand-in: idle instances stamped in order, each holding
    /// `per_instance` bytes, beside `leased` bytes of leased instances.
    struct FakePool {
        stamps: Mutex<Vec<u64>>,
        per_instance: u64,
        leased: AtomicU64,
    }

    fn fake(stamps: Vec<u64>, per_instance: u64, leased: u64) -> Arc<FakePool> {
        Arc::new(FakePool {
            stamps: Mutex::new(stamps),
            per_instance,
            leased: AtomicU64::new(leased),
        })
    }

    impl Trimmable for FakePool {
        fn oldest_spare(&self) -> Option<u64> {
            let stamps = self.stamps.lock();
            (stamps.len() > WARM_PER_PLUGIN).then(|| stamps[0])
        }
        fn drop_oldest_spare(&self) -> bool {
            let mut stamps = self.stamps.lock();
            if stamps.len() <= WARM_PER_PLUGIN {
                return false;
            }
            stamps.remove(0);
            true
        }
        fn memory_bytes(&self) -> u64 {
            self.stamps.lock().len() as u64 * self.per_instance + self.leased.load(Ordering::SeqCst)
        }
    }

    fn register(budget: &MemoryBudget, pool: &Arc<FakePool>) {
        let pool: Arc<dyn Trimmable> = pool.clone();
        budget.register(Arc::downgrade(&pool));
    }

    #[test]
    fn trimming_drops_the_oldest_idle_instances_across_plugins_down_to_warm_sets() {
        let budget = MemoryBudget::new(700);
        let a = fake(vec![0, 2, 4], 100, 200);
        let b = fake(vec![1, 3, 5], 100, 200);
        register(&budget, &a);
        register(&budget, &b);
        // Over 700, so trim down to the low watermark of 630:
        // 1000 -> 900 (a:0) -> 800 (b:1) -> 700 (a:2) -> 600 (b:3).
        assert_eq!(budget.trim(), 4);
        assert_eq!(a.oldest_spare(), None);
        assert_eq!(b.oldest_spare(), None);
        assert_eq!(budget.memory_bytes(), 600);
    }

    #[test]
    fn warm_sets_survive_any_pressure() {
        let budget = MemoryBudget::new(1);
        let a = fake(vec![0, 1], 1, 1_000_000);
        register(&budget, &a);
        assert_eq!(budget.trim(), 1);
        assert_eq!(budget.trim(), 0);
    }

    #[test]
    fn a_dropped_pool_is_forgotten() {
        let budget = MemoryBudget::new(0);
        let a = fake(vec![0, 1], 1, 0);
        register(&budget, &a);
        drop(a);
        assert_eq!(budget.trim(), 0);
        assert!(budget.pools.lock().is_empty());
    }

    #[test]
    fn under_the_budget_nothing_is_trimmed_even_above_the_low_watermark() {
        let budget = MemoryBudget::new(1000);
        let a = fake(vec![0, 1, 2], 100, 650);
        register(&budget, &a);
        assert_eq!(budget.trim(), 0);
        a.leased.store(750, Ordering::SeqCst);
        // Over the budget: down to 900, the low watermark, in two drops.
        assert_eq!(budget.trim(), 2);
        assert_eq!(budget.memory_bytes(), 850);
    }

    #[test]
    fn the_recycle_threshold_follows_the_budget_within_bounds() {
        let budget = |limit| MemoryBudget::new(limit).recycle_after();
        assert_eq!(budget(4 << 30), 64 << 20);
        assert_eq!(budget(64 << 20), 32 << 20);
        assert_eq!(budget(1 << 40), 512 << 20);
    }
}
