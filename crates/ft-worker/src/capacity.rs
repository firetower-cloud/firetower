//! What this machine has, and what of it Firetower is using.
//!
//! Reported to the control plane so a person choosing where to put work can see
//! whether there is room for it, and so a workspace that was stopped for going
//! over its memory can say so instead of looking like a crash.
//!
//! ## Whose disk is whose
//!
//! Two numbers, deliberately. `disk_used_mb` is the machine's, and it is here
//! as context — a host at 98% is worth knowing about wherever the bytes came
//! from. `disk_firetower_mb` is ours: images our sessions pulled, the cache
//! their builds left, the containers they started. Only the second is ever
//! offered for clearing, because the rest of that disk belongs to whoever owns
//! the machine and tidying it is not Firetower's to offer.
//!
//! ## Why the reclaimable figure is not Docker's
//!
//! `docker system df` calls an image reclaimable when no container is running
//! from it, which on a daemon shared by every session on a worker describes
//! every image the next session was about to use. Reclaiming on that number
//! would empty the image cache the worker's volume exists to keep — the one
//! whose absence makes every upgrade cost a fresh pull of postgres and node.
//!
//! So the safe figure here is the build cache, which is rebuildable by
//! definition and costs time rather than anything else. What Docker calls
//! reclaimable is carried separately, for an interface to offer as the
//! deliberate choice it is.

use ft_core::{Capacity, Measured};
use tokio::process::Command;

/// How long the daemon gets to answer before this gives up on it.
///
/// Short, and shorter than [`crate::docker::PATIENCE`]: this runs on a timer
/// and a wedged daemon must not hold the loop that reports everything else.
/// Missing numbers draw as no capacity block; a stalled worker draws as an
/// offline host.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

/// Everything about this machine worth reporting.
///
/// **Each probe says whether it answered, and the figures it did not produce
/// are still zero.** Both halves matter. The flags are what let a reader
/// tell "the daemon has nothing to reclaim" from "the daemon did not
/// answer", which were the same document before [`Measured`] existed. The
/// zeroes are what keep a control plane too old to read the flags behaving
/// exactly as it does today — it finds the seven numbers it is looking for,
/// in the places it looks, meaning what they have always meant.
pub async fn read() -> Capacity {
    let memory = memory();
    let disk = disk().await;
    let docker = docker_disk().await;

    let (memory_mb, memory_used_mb) = memory.unwrap_or((0, 0));
    let (disk_total_mb, disk_used_mb) = disk.unwrap_or((0, 0));
    let (disk_firetower_mb, disk_reclaimable_mb, disk_cached_images_mb) =
        docker.unwrap_or((0, 0, 0));

    Capacity {
        memory_mb,
        memory_used_mb,
        disk_total_mb,
        disk_used_mb,
        disk_firetower_mb,
        disk_reclaimable_mb,
        disk_cached_images_mb,
        measured: Measured {
            disk: disk.is_some(),
            docker_disk: docker.is_some(),
            memory: memory.is_some(),
        },
    }
}

/// What this worker may use, and what it is using.
///
/// The cgroup first. A worker in a container with `--memory` set has a ceiling
/// that is lower than the machine's, and the ceiling is what its sessions
/// actually get — reporting the machine's 32 GB to somebody whose worker will
/// be killed at 4 would be worse than reporting nothing.
///
/// `/proc/meminfo` is the fallback and is not namespaced, so in a container
/// with no ceiling it correctly reports the machine the container is on.
#[cfg(not(target_os = "macos"))]
pub(crate) fn memory() -> Option<(u64, u64)> {
    let limit = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|bytes| bytes / 1024 / 1024);

    let used = std::fs::read_to_string("/sys/fs/cgroup/memory.current")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|bytes| bytes / 1024 / 1024);

    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |key: &str| -> Option<u64> {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
            .map(|kb| kb / 1024)
    };

    // **`None` rather than zero when nothing could be read.** A cgroup with
    // no limit and an unreadable `/proc/meminfo` is a machine this worker
    // cannot measure, and saying so is different from saying it has no
    // memory. The caller puts the zero back for an old control plane.
    let total = limit.or_else(|| field("MemTotal:"))?;
    // Total less available, rather than `MemFree`: the kernel counts page cache
    // as used, and a machine that has read a large repository once would report
    // itself nearly full for no reason anybody would recognise.
    let used = used
        .or_else(|| Some(total.saturating_sub(field("MemAvailable:")?)))
        .unwrap_or(0);

    Some((total, used.min(total)))
}

/// Native workers have no Linux procfs or cgroups. Use the kernel's memory
/// counters instead; free and inactive pages are reclaimable, compressed pages
/// remain used. No subprocess is needed on the periodic reporting path.
#[cfg(target_os = "macos")]
pub(crate) fn memory() -> Option<(u64, u64)> {
    // mach2 exposes task ports and deallocation, but not this host-port entry.
    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
    }
    // SAFETY: this kernel entry takes no arguments and returns our host port.
    let host = unsafe { mach_host_self() };
    let value = memory_for_host(host);
    // SAFETY: release the send right acquired above, on this task.
    unsafe { mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), host) };
    value
}

/// **`None` is a kernel that did not answer**, which is not the same fact as
/// a machine with no memory — and before [`Measured`] the two were the same
/// `(0, 0)`.
#[cfg(target_os = "macos")]
fn memory_for_host(host: libc::mach_port_t) -> Option<(u64, u64)> {
    let mut bytes = 0_u64;
    let mut length = std::mem::size_of_val(&bytes);
    // SAFETY: hw.memsize writes a u64 into the initialized, correctly sized
    // buffer; the constant name is NUL-terminated and no new value is supplied.
    let result = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut bytes as *mut u64).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || length != std::mem::size_of_val(&bytes) {
        return None;
    }
    let total = bytes / 1024 / 1024;
    // SAFETY: the zeroed structure is valid for integer kernel counters, and
    // count describes its size in the integer units host_statistics64 expects.
    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let result = unsafe {
        libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            (&mut stats as *mut libc::vm_statistics64).cast(),
            &mut count,
        )
    };
    if result != libc::KERN_SUCCESS {
        return None;
    }
    // SAFETY: sysconf has no memory arguments; a failed lookup is nonpositive.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return None;
    }
    let reclaimable = u64::from(stats.free_count)
        + u64::from(stats.inactive_count)
        + u64::from(stats.speculative_count);
    let available = reclaimable.saturating_mul(page_size as u64) / 1024 / 1024;
    Some((total, total.saturating_sub(available)))
}

/// The disk the daemon keeps its images on, which on a worker is also the disk
/// the worker itself is on.
///
/// **`None` when `df` did not answer**, which is what `api::sessions` reads
/// as "unknown" and refuses nothing on. It used to be `(0, 0)` — a report of
/// a disk with nothing left, arriving in a guard that refuses a launch on a
/// machine that is low on disk, which read every unmeasurable machine as
/// full.
async fn disk() -> Option<(u64, u64)> {
    // `-P` for the one-line-per-filesystem format, `-m` for megabytes. Parsed
    // rather than asked of `statvfs` because a worker shells out for everything
    // else it wants to know, and this adds no dependency to do it.
    let out = run(Command::new("df").args(["-Pm", "/var/lib/docker"])).await?;

    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let mut fields = line.split_whitespace().skip(1);
    // A header with no row under it, or a row this cannot parse, is a probe
    // that did not answer rather than a disk of nothing.
    let total = fields.next()?.parse().ok()?;
    let used = fields.next()?.parse().ok()?;
    Some((total, used))
}

/// What Firetower is using of that disk: (ours, safe to clear, cached images).
///
/// **`None` when the daemon did not answer.** Zero is a *true* answer here —
/// a machine with no Docker on it genuinely uses none — so unlike the disk
/// total there is no sentinel available, and this is the figure
/// [`Measured::docker_disk`] exists for. `disk_reclaimable_mb` is the one it
/// matters most for: it is what an interface would offer as space somebody
/// can get back, and "nothing to reclaim" and "nobody could ask" must not be
/// the same answer.
async fn docker_disk() -> Option<(u64, u64, u64)> {
    let out = run(Command::new("docker").args(["system", "df", "--format", "json"])).await?;

    let (mut ours, mut safe, mut images) = (0, 0, 0);
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let size = row.get("Size").and_then(|v| v.as_str()).unwrap_or("0B");
        let reclaimable = row
            .get("Reclaimable")
            .and_then(|v| v.as_str())
            .unwrap_or("0B");
        let size = megabytes(size);
        ours += size;

        match row.get("Type").and_then(|v| v.as_str()) {
            // Rebuildable by definition: clearing it costs one slower build and
            // nothing else, which is what makes it the figure worth offering.
            Some("Build Cache") => safe += size,
            // Docker's own reclaimable, kept apart. See this module's header.
            Some("Images") => images += megabytes(reclaimable),
            _ => {}
        }
    }
    Some((ours, safe, images))
}

/// One of Docker's human sizes — `436MB`, `1.2GB`, `24.58kB` — as megabytes.
///
/// Rounded down, and zero for anything unrecognised. A size this cannot read is
/// a meter drawn slightly short, which is the right way to be wrong about how
/// much space somebody has.
fn megabytes(size: &str) -> u64 {
    let size = size.trim();
    // Docker writes `436MB (99%)` in the reclaimable column.
    let size = size.split_whitespace().next().unwrap_or(size);

    let digits = size
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .trim();
    let unit = &size[digits.len()..];
    let Ok(number) = digits.parse::<f64>() else {
        return 0;
    };

    // Docker's units are powers of 1000, not 1024 — `docker system df` prints
    // what `units.HumanSize` produced, and that divides by 1000.
    let scale = match unit.to_ascii_lowercase().as_str() {
        "b" => 1.0 / 1_000_000.0,
        "kb" => 1.0 / 1000.0,
        "mb" => 1.0,
        "gb" => 1000.0,
        "tb" => 1_000_000.0,
        _ => return 0,
    };
    (number * scale) as u64
}

/// Run a command, or give up on it. See [`PATIENCE`].
async fn run(command: &mut Command) -> Option<std::process::Output> {
    command
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(PATIENCE, command.output()).await {
        Ok(Ok(out)) if out.status.success() => Some(out),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn unavailable_kernel_stats_do_not_report_all_memory_free() {
        // A null host port is rejected by the real kernel statistics call,
        // and the honest answer to that is "I could not measure" rather than
        // "this machine has no memory".
        assert_eq!(memory_for_host(0), None);
    }

    /// A daemon that never replies must not leave a process behind each tick.
    #[tokio::test]
    async fn a_timed_out_diagnostic_is_terminated() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let mut command = Command::new("sh");
        command.args(["-c", "echo $$ > \"$1\"; exec sleep 60", "diagnostic"]);
        command.arg(&pid_file);
        assert!(run(&mut command).await.is_none());
        let pid: i32 = std::fs::read_to_string(pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        for _ in 0..100 {
            // SAFETY: signal 0 checks existence only, and this is our child PID.
            if unsafe { libc::kill(pid, 0) } == -1 {
                assert_eq!(
                    std::io::Error::last_os_error().raw_os_error(),
                    Some(libc::ESRCH)
                );
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("timed-out diagnostic still exists");
    }

    #[test]
    fn dockers_sizes_are_read_in_its_own_units() {
        assert_eq!(megabytes("436MB"), 436);
        assert_eq!(megabytes("1.2GB"), 1200);
        assert_eq!(megabytes("2TB"), 2_000_000);
        assert_eq!(megabytes("0B"), 0);
        // Under a megabyte rounds down to none, which is what a meter should
        // show for it.
        assert_eq!(megabytes("24.58kB"), 0);
    }

    /// The reclaimable column carries a percentage after the size.
    #[test]
    fn a_size_with_a_percentage_after_it_is_still_a_size() {
        assert_eq!(megabytes("436MB (99%)"), 436);
    }

    /// A size this cannot read must be zero rather than a panic or a guess: it
    /// is drawn as free space somebody is about to rely on.
    #[test]
    fn anything_unrecognised_is_no_space_rather_than_a_guess() {
        assert_eq!(megabytes(""), 0);
        assert_eq!(megabytes("lots"), 0);
        assert_eq!(megabytes("12PB"), 0);
        assert_eq!(megabytes("MB"), 0);
    }

    /// Whatever this machine is, it has some memory and is using some of it,
    /// and it can never be using more than it has — which is what the meters
    /// drawn from this assume.
    #[test]
    fn a_machine_reports_memory_it_could_actually_have() {
        let (total, used) = memory().expect("this machine can be measured");
        assert!(total > 0, "no total memory");
        assert!(used <= total, "using {used} of {total}");
    }

    /// **A figure that could not be read is still a zero on the wire.**
    ///
    /// The flags are the new half; this is the half that keeps a control
    /// plane too old to read them behaving exactly as it does today. It
    /// finds seven numbers where it has always found seven numbers, and a
    /// probe that failed puts the same zero there it has always put.
    #[tokio::test]
    async fn a_probe_that_fails_still_leaves_the_zero_an_old_reader_expects() {
        // `docker system df` is not answering in a test process, and on most
        // machines `df /var/lib/docker` is not either — so this reads
        // whatever this machine actually gives and asserts the invariant
        // rather than a value.
        let now = read().await;

        if !now.measured.docker_disk {
            assert_eq!(now.disk_firetower_mb, 0);
            assert_eq!(now.disk_reclaimable_mb, 0);
            assert_eq!(now.disk_cached_images_mb, 0);
        }
        if !now.measured.disk {
            assert_eq!(now.disk_total_mb, 0);
            assert_eq!(now.disk_used_mb, 0);
        }
        if !now.measured.memory {
            assert_eq!(now.memory_mb, 0);
            assert_eq!(now.memory_used_mb, 0);
        }
    }
}
