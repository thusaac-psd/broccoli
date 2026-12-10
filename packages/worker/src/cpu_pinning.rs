//! Which CPUs judged programs run on, and which the worker itself uses.
//!
//! A program's time is only comparable between submissions when nothing else
//! shares its core. At startup the worker splits the CPUs it may use into
//! judging cores and housekeeping CPUs ([`plan`]): every `isolate --run` is
//! pinned to one judging core for its whole run (its keeper and every process
//! it starts inherit the pin), and the worker's own threads (its runtime, test
//! data downloads and hashing, `isolate --init`) stay on the housekeeping CPUs.
//!
//! The split is derived from the machine, never configured:
//!
//! - **Isolated CPUs.** When the kernel isolates CPUs (`isolcpus=`, read from
//!   `/sys/devices/system/cpu/isolated`) and the worker may run on some of
//!   them, those are the judging cores: the administrator has already taken
//!   them away from everything else. A CPU the worker's cgroup does not allow
//!   (a container's cpuset that leaves it out) is not used.
//! - **Otherwise** the worker reserves whole physical cores from the CPUs it
//!   may use (its affinity, which a container's cpuset or `taskset` narrows):
//!   never the core holding its lowest CPU, which keeps interrupts and the
//!   rest of the system, and as many of the highest-numbered cores as
//!   [`cores_wanted`] asks for. A judging core's SMT siblings are left idle by
//!   the worker, since they share its caches and execution units.
//!
//! With isolated CPUs the kernel balances no load across them, so each run is
//! pinned to exactly one CPU, never a set. Runs that are live at once (an
//! interactive problem's solution and interactor, joined by FIFOs) each take
//! the judging core fewest live runs hold ([`JudgingCores::lease`]), so a pair
//! runs side by side on two cores while there are two. Pinning only says where
//! a process is scheduled: a FIFO between two pinned processes blocks and wakes
//! as between any two, on one core or two.
//!
//! When the machine leaves nothing to split (one physical core, an affinity
//! that cannot be read), the worker pins nothing and says so in its log.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

/// A set of CPU numbers.
pub type CpuSet = BTreeSet<usize>;

/// Parse a kernel CPU list (`0-3,8,10-11`); an empty or blank list is empty.
pub fn parse_cpu_list(list: &str) -> Result<CpuSet, String> {
    let mut cpus = CpuSet::new();
    for part in list.trim().split(',').filter(|p| !p.trim().is_empty()) {
        let part = part.trim();
        let number = |s: &str| {
            s.parse::<usize>()
                .map_err(|_| format!("invalid CPU list item `{part}` in `{list}`"))
        };
        match part.split_once('-') {
            Some((start, end)) => {
                let (start, end) = (number(start)?, number(end)?);
                if start > end {
                    return Err(format!("descending CPU range `{part}` in `{list}`"));
                }
                cpus.extend(start..=end);
            }
            None => {
                cpus.insert(number(part)?);
            }
        }
    }
    Ok(cpus)
}

/// Format a CPU set as a kernel CPU list (`0-3,8`).
pub fn format_cpu_list(cpus: &CpuSet) -> String {
    let mut parts = Vec::new();
    let mut iter = cpus.iter().copied().peekable();
    while let Some(start) = iter.next() {
        let mut end = start;
        while iter.peek() == Some(&(end + 1)) {
            end = iter.next().unwrap_or(end);
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
    }
    parts.join(",")
}

/// What the worker reads about the machine's CPUs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Topology {
    /// The CPUs the worker may run on: its affinity at startup.
    pub allowed: CpuSet,
    /// The kernel's isolated CPUs that the worker may be pinned to.
    pub isolated: CpuSet,
    /// Each CPU's SMT siblings, itself included. A CPU missing here is a core
    /// of its own.
    pub siblings: BTreeMap<usize, CpuSet>,
}

impl Topology {
    fn siblings_of(&self, cpu: usize) -> CpuSet {
        self.siblings
            .get(&cpu)
            .cloned()
            .unwrap_or_else(|| CpuSet::from([cpu]))
    }

    /// The physical cores among `cpus`, each as the CPUs of `cpus` it holds,
    /// ordered by their lowest CPU.
    fn cores(&self, cpus: &CpuSet) -> Vec<CpuSet> {
        let mut seen = CpuSet::new();
        let mut cores = Vec::new();
        for &cpu in cpus {
            if seen.contains(&cpu) {
                continue;
            }
            let mut core = self.siblings_of(cpu);
            core.insert(cpu);
            seen.extend(core.iter().copied());
            cores.push(core.intersection(cpus).copied().collect());
        }
        cores
    }
}

/// Where the judging cores came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The kernel's isolated CPUs.
    Isolated,
    /// Physical cores the worker reserved from the CPUs it may use.
    Reserved,
}

/// The split of the worker's CPUs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The CPUs runs are pinned to, in the order they are handed out.
    pub judging: Vec<usize>,
    /// The CPUs the worker's own threads keep to. Empty leaves the worker's
    /// affinity as it was.
    pub housekeeping: CpuSet,
    pub source: Source,
}

/// Judging cores to reserve when the kernel isolates none: one for each run a
/// slot may have live at once, a program and the program it talks to.
pub fn cores_wanted(slots: usize) -> usize {
    slots.max(1) * 2
}

/// Split the worker's CPUs for `slots` concurrent judgings; `None` when there
/// is nothing to split.
pub fn plan(topology: &Topology, slots: usize) -> Option<Plan> {
    if !topology.isolated.is_empty() {
        // One CPU of each physical core first: a sibling is handed out only
        // once every core holds a run.
        let cores = topology.cores(&topology.isolated);
        let depth = cores.iter().map(CpuSet::len).max().unwrap_or(0);
        let judging = (0..depth)
            .flat_map(|i| cores.iter().filter_map(move |core| core.iter().nth(i)))
            .copied()
            .collect();
        let housekeeping = topology
            .allowed
            .difference(&topology.isolated)
            .copied()
            .collect();
        return Some(Plan {
            judging,
            housekeeping,
            source: Source::Isolated,
        });
    }

    let cores = topology.cores(&topology.allowed);
    // The first core stays with the system; the judging cores come from the
    // top, away from it.
    let candidates = cores.get(1..).unwrap_or_default();
    if candidates.is_empty() {
        return None;
    }
    let taken = &candidates[candidates.len().saturating_sub(cores_wanted(slots))..];
    let judging = taken
        .iter()
        .filter_map(|core| core.first().copied())
        .collect();
    // A judging core is reserved whole: its siblings too.
    let reserved: CpuSet = taken.iter().flatten().copied().collect();
    let housekeeping = topology.allowed.difference(&reserved).copied().collect();
    Some(Plan {
        judging,
        housekeeping,
        source: Source::Reserved,
    })
}

/// The judging cores runs take, shared by every run on this worker.
#[derive(Debug, Clone)]
pub struct JudgingCores(Arc<Mutex<Vec<(usize, usize)>>>);

impl JudgingCores {
    /// Cores handed out in the order given; `None` for an empty list.
    pub fn new(cpus: &[usize]) -> Option<Self> {
        if cpus.is_empty() {
            return None;
        }
        Some(Self(Arc::new(Mutex::new(
            cpus.iter().map(|&cpu| (cpu, 0)).collect(),
        ))))
    }

    /// Take the core the fewest live runs hold, the earliest of those on a
    /// tie, until the lease drops. Never waits: with more live runs than
    /// cores, runs share.
    pub fn lease(&self) -> CoreLease {
        let mut cores = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let index = (0..cores.len())
            .min_by_key(|&i| (cores[i].1, i))
            .unwrap_or(0);
        cores[index].1 += 1;
        CoreLease {
            cores: self.clone(),
            index,
            cpu: cores[index].0,
        }
    }

    /// The cores, in the order they are handed out.
    pub fn cpus(&self) -> Vec<usize> {
        let cores = self.0.lock().unwrap_or_else(|e| e.into_inner());
        cores.iter().map(|&(cpu, _)| cpu).collect()
    }
}

/// One run's hold on a judging core; dropping it frees the core.
#[derive(Debug)]
pub struct CoreLease {
    cores: JudgingCores,
    index: usize,
    cpu: usize,
}

impl CoreLease {
    pub fn cpu(&self) -> usize {
        self.cpu
    }
}

impl Drop for CoreLease {
    fn drop(&mut self) {
        let mut cores = self.cores.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(core) = cores.get_mut(self.index) {
            core.1 = core.1.saturating_sub(1);
        }
    }
}

/// This process's judging cores, set once at startup by [`pin_worker`].
static INSTALLED: OnceLock<JudgingCores> = OnceLock::new();

/// The judging cores [`pin_worker`] chose, if it pinned this worker.
pub fn installed() -> Option<JudgingCores> {
    INSTALLED.get().cloned()
}

/// What [`pin_worker`] did, logged once logging is up.
#[derive(Debug)]
pub enum Outcome {
    Pinned(Plan),
    /// The worker's own threads could not be kept to the housekeeping CPUs;
    /// runs are still pinned.
    PinnedRunsOnly(Plan, String),
    NotPinned(String),
}

impl Outcome {
    pub fn log(&self) {
        match self {
            Outcome::Pinned(plan) => tracing::info!(
                judging_cpus = %format_cpu_list(&plan.judging.iter().copied().collect()),
                housekeeping_cpus = %format_cpu_list(&plan.housekeeping),
                source = ?plan.source,
                "Pinning judged programs to dedicated CPUs"
            ),
            Outcome::PinnedRunsOnly(plan, reason) => tracing::warn!(
                judging_cpus = %format_cpu_list(&plan.judging.iter().copied().collect()),
                source = ?plan.source,
                reason = %reason,
                "Pinning judged programs to dedicated CPUs, but the worker's own threads are not kept off them"
            ),
            Outcome::NotPinned(reason) => tracing::warn!(
                reason = %reason,
                "Judged programs are not pinned to dedicated CPUs"
            ),
        }
    }
}

/// Split this machine's CPUs for `slots` concurrent judgings, keep the calling
/// thread (and every thread it starts afterwards) to the housekeeping CPUs, and
/// record the judging cores for the sandbox ([`installed`]). Call it on the
/// main thread before any other thread starts, so the whole process follows.
pub fn pin_worker(slots: usize) -> Outcome {
    let topology = match linux::detect() {
        Ok(topology) => topology,
        Err(reason) => return Outcome::NotPinned(reason),
    };
    let Some(plan) = plan(&topology, slots) else {
        return Outcome::NotPinned(format!(
            "the CPUs this worker may use ({}) hold one physical core, with none to spare for judging",
            format_cpu_list(&topology.allowed)
        ));
    };
    let Some(cores) = JudgingCores::new(&plan.judging) else {
        return Outcome::NotPinned("no judging CPU is left".into());
    };
    let _ = INSTALLED.set(cores);
    if plan.housekeeping.is_empty() {
        return Outcome::PinnedRunsOnly(
            plan,
            "every CPU this worker may use is isolated, leaving none for its own threads".into(),
        );
    }
    match linux::pin_current_thread(&plan.housekeeping) {
        Ok(()) => Outcome::Pinned(plan),
        Err(e) => Outcome::PinnedRunsOnly(plan, format!("sched_setaffinity failed: {e}")),
    }
}

/// The CPU affinity system calls; elsewhere every call reports it is not
/// supported, and the worker pins nothing.
pub mod linux {
    use super::{CpuSet, Topology, parse_cpu_list};

    const SYS_CPU: &str = "/sys/devices/system/cpu";

    /// Read the worker's CPUs: its affinity, the isolated CPUs it may be
    /// pinned to, and each allowed or isolated CPU's SMT siblings.
    pub fn detect() -> Result<Topology, String> {
        let allowed = current_affinity().map_err(|e| format!("sched_getaffinity failed: {e}"))?;
        let isolated = match std::fs::read_to_string(format!("{SYS_CPU}/isolated")) {
            Ok(list) => parse_cpu_list(&list)?,
            Err(_) => CpuSet::new(),
        };
        // isolcpus takes the isolated CPUs out of every process's default
        // affinity, but a cgroup's cpuset may still leave them out: keep only
        // the ones a thread can actually be pinned to.
        let isolated: CpuSet = isolated
            .into_iter()
            .filter(|&cpu| can_pin_to(cpu))
            .collect();
        let mut siblings = std::collections::BTreeMap::new();
        for &cpu in allowed.union(&isolated) {
            if let Ok(list) =
                std::fs::read_to_string(format!("{SYS_CPU}/cpu{cpu}/topology/thread_siblings_list"))
                && let Ok(set) = parse_cpu_list(&list)
                && !set.is_empty()
            {
                siblings.insert(cpu, set);
            }
        }
        Ok(Topology {
            allowed,
            isolated,
            siblings,
        })
    }

    /// Whether a thread may be pinned to `cpu`, tried on a thread of its own.
    fn can_pin_to(cpu: usize) -> bool {
        std::thread::spawn(move || pin_current_thread(&CpuSet::from([cpu])).is_ok())
            .join()
            .unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    pub fn cpu_set(cpus: &CpuSet) -> std::io::Result<libc::cpu_set_t> {
        // SAFETY: cpu_set_t is a plain bit array; all zeroes is the empty set.
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        let capacity = std::mem::size_of::<libc::cpu_set_t>() * 8;
        for &cpu in cpus {
            if cpu >= capacity {
                return Err(std::io::Error::other(format!(
                    "CPU {cpu} is past the {capacity} a cpu_set_t holds"
                )));
            }
            // SAFETY: `cpu` is below the set's capacity, checked above.
            unsafe { libc::CPU_SET(cpu, &mut set) };
        }
        Ok(set)
    }

    /// Keep the calling thread to `cpus`.
    #[cfg(target_os = "linux")]
    pub fn pin_current_thread(cpus: &CpuSet) -> std::io::Result<()> {
        let set = cpu_set(cpus)?;
        set_affinity(&set)
    }

    /// `sched_setaffinity` on the calling thread. Async-signal-safe: a child
    /// calls it between fork and exec.
    #[cfg(target_os = "linux")]
    pub fn set_affinity(set: &libc::cpu_set_t) -> std::io::Result<()> {
        // SAFETY: `set` is a valid cpu_set_t of the size passed.
        let rc = unsafe { libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), set) };
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// The calling thread's affinity.
    #[cfg(target_os = "linux")]
    pub fn current_affinity() -> std::io::Result<CpuSet> {
        // SAFETY: as in `cpu_set`.
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        // SAFETY: `set` is a valid, writable cpu_set_t of the size passed.
        let rc =
            unsafe { libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let capacity = std::mem::size_of::<libc::cpu_set_t>() * 8;
        // SAFETY: CPU_ISSET reads a bit below the set's capacity.
        Ok((0..capacity)
            .filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, &set) })
            .collect())
    }

    #[cfg(not(target_os = "linux"))]
    pub fn pin_current_thread(_cpus: &CpuSet) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    #[cfg(not(target_os = "linux"))]
    pub fn current_affinity() -> std::io::Result<CpuSet> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpus(list: &str) -> CpuSet {
        parse_cpu_list(list).unwrap()
    }

    /// `pairs` SMT pairs `(n, n + pairs)`, as x86 numbers them.
    fn smt_siblings(pairs: usize) -> BTreeMap<usize, CpuSet> {
        (0..pairs)
            .flat_map(|n| {
                let core = CpuSet::from([n, n + pairs]);
                [(n, core.clone()), (n + pairs, core)]
            })
            .collect()
    }

    fn topology(allowed: &str, isolated: &str, siblings: BTreeMap<usize, CpuSet>) -> Topology {
        Topology {
            allowed: cpus(allowed),
            isolated: cpus(isolated),
            siblings,
        }
    }

    #[test]
    fn cpu_lists_parse_and_format_as_the_kernel_writes_them() {
        assert_eq!(cpus("0-3,8,10-11\n"), CpuSet::from([0, 1, 2, 3, 8, 10, 11]));
        assert_eq!(cpus(""), CpuSet::new());
        assert_eq!(cpus("\n"), CpuSet::new());
        assert_eq!(format_cpu_list(&cpus("0-3,8,10-11")), "0-3,8,10-11");
        assert!(parse_cpu_list("3-1").is_err());
        assert!(parse_cpu_list("a").is_err());
    }

    #[test]
    fn without_isolated_cpus_the_top_cores_judge_and_the_first_stays_with_the_system() {
        let plan = plan(&topology("0-3", "", BTreeMap::new()), 1).unwrap();
        assert_eq!(plan.source, Source::Reserved);
        assert_eq!(plan.judging, vec![2, 3]);
        assert_eq!(plan.housekeeping, cpus("0-1"));
    }

    #[test]
    fn a_judging_cores_smt_sibling_is_left_idle() {
        let plan = plan(&topology("0-7", "", smt_siblings(4)), 1).unwrap();
        assert_eq!(plan.judging, vec![2, 3]);
        assert_eq!(plan.housekeeping, cpus("0-1,4-5"));
    }

    #[test]
    fn two_cores_judge_on_one_and_keep_the_other() {
        let plan = plan(&topology("0-1", "", BTreeMap::new()), 1).unwrap();
        assert_eq!(plan.judging, vec![1]);
        assert_eq!(plan.housekeeping, cpus("0"));
    }

    #[test]
    fn one_physical_core_pins_nothing() {
        assert_eq!(plan(&topology("0", "", BTreeMap::new()), 1), None);
        assert_eq!(plan(&topology("0-1", "", smt_siblings(1)), 1), None);
    }

    #[test]
    fn more_slots_reserve_more_cores() {
        let plan = plan(&topology("0-7", "", BTreeMap::new()), 2).unwrap();
        assert_eq!(plan.judging, vec![4, 5, 6, 7]);
        assert_eq!(plan.housekeeping, cpus("0-3"));
    }

    #[test]
    fn a_containers_cpuset_bounds_the_cores_reserved() {
        // Allowed only CPUs 2, 3, 6 and 7 of a 4-core, 8-thread machine.
        let plan = plan(&topology("2-3,6-7", "", smt_siblings(4)), 1).unwrap();
        assert_eq!(plan.judging, vec![3]);
        assert_eq!(plan.housekeeping, cpus("2,6"));
    }

    #[test]
    fn isolated_cpus_are_the_judging_cores() {
        // isolcpus=2,3: the worker's affinity leaves them out.
        let plan = plan(&topology("0-1", "2-3", BTreeMap::new()), 1).unwrap();
        assert_eq!(plan.source, Source::Isolated);
        assert_eq!(plan.judging, vec![2, 3]);
        assert_eq!(plan.housekeeping, cpus("0-1"));
    }

    #[test]
    fn isolated_siblings_are_handed_out_after_every_core() {
        let plan = plan(&topology("0-1,4-5", "2-3,6-7", smt_siblings(4)), 1).unwrap();
        assert_eq!(plan.judging, vec![2, 3, 6, 7]);
        assert_eq!(plan.housekeeping, cpus("0-1,4-5"));
    }

    #[test]
    fn an_affinity_that_includes_the_isolated_cpus_keeps_the_worker_off_them() {
        let plan = plan(&topology("0-3", "2-3", BTreeMap::new()), 1).unwrap();
        assert_eq!(plan.judging, vec![2, 3]);
        assert_eq!(plan.housekeeping, cpus("0-1"));
    }

    #[test]
    fn a_worker_allowed_only_isolated_cpus_leaves_its_own_threads_as_they_are() {
        let plan = plan(&topology("2-3", "2-3", BTreeMap::new()), 1).unwrap();
        assert_eq!(plan.judging, vec![2, 3]);
        assert!(plan.housekeeping.is_empty());
    }

    #[test]
    fn runs_live_at_once_take_different_cores_while_there_are_enough() {
        let cores = JudgingCores::new(&[6, 7]).unwrap();
        let solution = cores.lease();
        let interactor = cores.lease();
        assert_eq!((solution.cpu(), interactor.cpu()), (6, 7));
        // A third shares the core fewest runs hold, the first on a tie.
        let third = cores.lease();
        assert_eq!(third.cpu(), 6);
        drop(third);
        drop(solution);
        // Core 6 is free again; core 7 still holds a run.
        assert_eq!(cores.lease().cpu(), 6);
        drop(interactor);
        assert_eq!(cores.lease().cpu(), 6, "a lone run takes the first core");
        assert!(JudgingCores::new(&[]).is_none());
    }

    /// A child pinned between fork and exec runs on that CPU only.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_pins_itself_before_it_execs() {
        use std::os::unix::process::CommandExt;

        let cpu = *linux::current_affinity().unwrap().last().unwrap();
        let set = linux::cpu_set(&CpuSet::from([cpu])).unwrap();
        let mut command = std::process::Command::new("grep");
        command.args(["Cpus_allowed_list", "/proc/self/status"]);
        // SAFETY: one async-signal-safe system call on a value the closure owns.
        unsafe {
            command.pre_exec(move || linux::set_affinity(&set));
        }
        let output = command.output().unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let list = stdout.trim().rsplit(':').next().unwrap();
        assert_eq!(parse_cpu_list(list).unwrap(), CpuSet::from([cpu]));
    }
}
