//! What fetching the next task's test data beside a timed run does to that
//! run. Three programs, bound by CPU, by memory bandwidth and by disk, each
//! timed alone, beside a 512 MiB fetch into the worker's file cache, and
//! beside the same fetch held to the time between runs
//! ([`worker::models::operation::timed_runs`]). Prints wall and CPU time per
//! program; asserts nothing about time.
//!
//! `cargo test -p worker --test prefetch_interference -- --ignored --nocapture`
//!
//! With `PREFETCH_INTERFERENCE_ISOLATE_BOX=<box id>` each program runs in
//! that isolate box (`isolate --cg`), timed by isolate's own accounting as a
//! judge's run is. Run under `taskset` to stand for a lab machine's few cores.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::storage::BlobStore;
use common::storage::filesystem::FilesystemBlobStore;
use worker::models::operation::file_cacher::{BlobStoreFileCacher, FileCacher};
use worker::models::operation::timed_runs::TimedRuns;

const CPU: &str = "int main(void){volatile unsigned long x=1;for(unsigned long i=0;i<600000000UL;i++)x=x*6364136223846793005UL+1442695040888963407UL;return (int)(x&1);}";
const MEMORY: &str = "#include <stdlib.h>\nint main(void){unsigned long n=64UL<<20;unsigned long*a=malloc(n*8);for(unsigned long i=0;i<n;i++)a[i]=i;unsigned long s=0;for(int r=0;r<6;r++)for(unsigned long i=0;i<n;i+=8)s+=a[i];return (int)(s&1);}";
const DISK: &str = "#include <stdio.h>\n#include <stdlib.h>\n#include <unistd.h>\nint main(int c,char**v){static char b[1<<20];FILE*f=fopen(v[1],\"w\");for(int i=0;i<256;i++){b[0]=i;fwrite(b,1,sizeof b,f);}fflush(f);fsync(fileno(f));fclose(f);f=fopen(v[1],\"r\");long t=0;size_t n;while((n=fread(b,1,sizeof b,f))>0)t+=n;fclose(f);unlink(v[1]);return t==0;}";

/// Runs of each program in each setting; the median is printed.
const TRIALS: usize = 7;

/// Wall and CPU (user + system) time of one run.
#[derive(Clone, Copy)]
struct Timing {
    wall: Duration,
    cpu: Duration,
}

fn compile(dir: &Path, name: &str, source: &str) -> PathBuf {
    let src = dir.join(format!("{name}.c"));
    let bin = dir.join(name);
    std::fs::write(&src, source).unwrap();
    let status = std::process::Command::new("gcc")
        .args(["-O1", "-o"])
        .arg(&bin)
        .arg(&src)
        .status()
        .unwrap();
    assert!(status.success(), "compile {name}");
    bin
}

/// Run `bin` to its end and time it: in the isolate box the environment
/// names, or as a plain child process.
fn timed(bin: &Path, scratch: &Path) -> Timing {
    match std::env::var("PREFETCH_INTERFERENCE_ISOLATE_BOX") {
        Ok(box_id) => timed_in_isolate(bin, &box_id),
        Err(_) => timed_as_child(bin, scratch),
    }
}

/// Run `bin` in isolate box `box_id` and read its times from isolate's meta
/// file (`time` is CPU time, `time-wall` wall time).
fn timed_in_isolate(bin: &Path, box_id: &str) -> Timing {
    let isolate = |args: &[&str]| {
        let out = std::process::Command::new("isolate")
            .arg("--cg")
            .arg(format!("--box-id={box_id}"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success() || args.contains(&"--run"),
            "isolate {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    isolate(&["--cleanup"]);
    let root = String::from_utf8(isolate(&["--init"]).stdout).unwrap();
    let inside = Path::new(root.trim()).join("box");
    std::fs::copy(bin, inside.join("prog")).unwrap();
    let meta = tempfile::NamedTempFile::new().unwrap();
    let meta_path = meta.path().to_str().unwrap().to_string();
    let out = isolate(&[
        "--run",
        &format!("--meta={meta_path}"),
        "--cg-mem=2097152",
        "--fsize=1048576",
        "--processes=1",
        "--time=30",
        "--wall-time=60",
        "--",
        "./prog",
        "io.tmp",
    ]);
    let meta = std::fs::read_to_string(&meta_path).unwrap();
    let field = |name: &str| {
        meta.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}:")))
            .unwrap_or_else(|| {
                panic!(
                    "no {name} in meta {meta}; stderr {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
            .parse::<f64>()
            .unwrap()
    };
    let timing = Timing {
        wall: Duration::from_secs_f64(field("time-wall")),
        cpu: Duration::from_secs_f64(field("time")),
    };
    isolate(&["--cleanup"]);
    timing
}

/// Run `bin` to its end and time it by the kernel's accounting of the child.
fn timed_as_child(bin: &Path, scratch: &Path) -> Timing {
    let start = Instant::now();
    let mut child = std::process::Command::new(bin)
        .arg(scratch.join("io.tmp"))
        .spawn()
        .unwrap();
    let pid = child.id() as libc::pid_t;
    let mut status = 0;
    // SAFETY: an all-zero rusage is a valid value for wait4 to fill.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: pid is this process's child; both out-pointers are valid.
    let reaped = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
    assert_eq!(reaped, pid);
    let wall = start.elapsed();
    let _ = child.try_wait();
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    Timing {
        wall,
        cpu: tv(usage.ru_utime) + tv(usage.ru_stime),
    }
}

/// How the fetch beside the run behaves.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    Fetch,
    FetchBetweenRuns,
}

async fn trial(
    bin: &Path,
    scratch: &Path,
    store: Arc<dyn BlobStore>,
    hash: &str,
    beside: Beside,
) -> Timing {
    let runs = TimedRuns::default();
    let cache = tempfile::tempdir().unwrap();
    let cacher = Arc::new(
        BlobStoreFileCacher::new(store, cache.path().to_path_buf(), u64::MAX, None)
            .await
            .unwrap()
            .with_timed_runs(runs.clone()),
    );
    // The run is timed from before the fetch starts, as a read-ahead's is.
    let run = runs.timed();
    let fetch = (beside != Beside::Nothing).then(|| {
        let (cacher, hash) = (cacher.clone(), hash.to_string());
        tokio::spawn(async move { cacher.warm(&hash).await.unwrap() })
    });
    if beside == Beside::Fetch {
        // An ungated fetch: the timed mark is dropped so it runs freely.
        drop(run);
        let timing = tokio::task::block_in_place(|| timed(bin, scratch));
        fetch.unwrap().await.unwrap();
        return timing;
    }
    let timing = tokio::task::block_in_place(|| timed(bin, scratch));
    drop(run);
    if let Some(fetch) = fetch {
        fetch.await.unwrap();
    }
    timing
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement; run with --ignored --nocapture"]
async fn measure_what_a_fetch_beside_a_timed_run_costs_it() {
    let dir = tempfile::tempdir().unwrap();
    let programs = [
        ("cpu", compile(dir.path(), "cpu", CPU)),
        ("memory", compile(dir.path(), "memory", MEMORY)),
        ("disk", compile(dir.path(), "disk", DISK)),
    ];
    let store_dir = tempfile::tempdir().unwrap();
    let store: Arc<dyn BlobStore> = Arc::new(
        FilesystemBlobStore::new(store_dir.path().to_path_buf(), u64::MAX)
            .await
            .unwrap(),
    );
    // 512 MiB that does not compress or dedupe.
    let mut data = vec![0u8; 512 << 20];
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for chunk in data.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
    }
    let hash = store.put(&data).await.unwrap().to_hex();
    drop(data);

    println!(
        "{:<8} {:<22} {:>10} {:>10} {:>16}",
        "program", "beside the run", "wall ms", "cpu ms", "wall range ms"
    );
    for (name, bin) in &programs {
        for beside in [Beside::Nothing, Beside::Fetch, Beside::FetchBetweenRuns] {
            let mut runs = Vec::new();
            for _ in 0..TRIALS {
                runs.push(trial(bin, dir.path(), store.clone(), &hash, beside).await);
            }
            runs.sort_by_key(|t| t.wall);
            let median = runs[TRIALS / 2];
            let (min, max) = (runs[0], runs[TRIALS - 1]);
            let label = match beside {
                Beside::Nothing => "nothing",
                Beside::Fetch => "a 512 MiB fetch",
                Beside::FetchBetweenRuns => "the fetch, between runs",
            };
            println!(
                "{name:<8} {label:<22} {:>10} {:>10} {:>16}",
                median.wall.as_millis(),
                median.cpu.as_millis(),
                format!("{}-{}", min.wall.as_millis(), max.wall.as_millis()),
            );
        }
    }
}
