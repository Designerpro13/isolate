//! Seccomp deny-list filter, handed to bubblewrap via `--seccomp <fd>`.
//!
//! This is a second isolation layer behind the namespaces: a default-allow
//! filter (WebKitGTK needs a broad syscall set) that returns `EPERM` for
//! syscalls a viewer never needs but an escape attempt would. Syscalls from a
//! foreign ABI (32-bit compat, x32) are also refused, since their numbers
//! would otherwise bypass the list.
//!
//! The program is built by hand as classic BPF so no extra crate is needed.

/// Syscalls refused with `EPERM`.
#[cfg(target_os = "linux")]
fn denied_syscalls() -> Vec<i64> {
    let mut v: Vec<i64> = vec![
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_bpf,
        libc::SYS_userfaultfd,
        libc::SYS_perf_event_open,
        libc::SYS_kexec_load,
        libc::SYS_kexec_file_load,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_swapoff,
        libc::SYS_open_by_handle_at,
    ];
    v.sort_unstable();
    v.dedup();
    v
}

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JEQ_K: u16 = 0x15;
const BPF_JSET_K: u16 = 0x45;
const BPF_RET_K: u16 = 0x06;

const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const EPERM: u32 = 1;

const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xC000_00B7;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const AUDIT_ARCH: u32 = 0;

/// One classic-BPF instruction (`struct sock_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Insn {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

/// Which branch of a conditional jump leads to the "deny" instruction.
#[derive(Clone, Copy)]
enum DenyOn {
    True,
    False,
}

/// Build the BPF program for the given denied syscall numbers.
/// `audit_arch` is the architecture the filter is valid for.
fn build_program(denied: &[i64], audit_arch: u32, reject_x32: bool) -> Vec<Insn> {
    // (instruction, deny-jump marker)
    let mut prog: Vec<(Insn, Option<DenyOn>)> = Vec::new();
    let ld = |off| Insn { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: off };

    // Foreign architecture -> deny.
    prog.push((ld(OFFSET_ARCH), None));
    prog.push((
        Insn { code: BPF_JEQ_K, jt: 0, jf: 0, k: audit_arch },
        Some(DenyOn::False),
    ));

    prog.push((ld(OFFSET_NR), None));
    if reject_x32 {
        // x32 syscalls share the x86_64 audit arch but have bit 30 set in the number.
        prog.push((
            Insn { code: BPF_JSET_K, jt: 0, jf: 0, k: 0x4000_0000 },
            Some(DenyOn::True),
        ));
    }
    for nr in denied {
        prog.push((
            Insn { code: BPF_JEQ_K, jt: 0, jf: 0, k: *nr as u32 },
            Some(DenyOn::True),
        ));
    }
    prog.push((
        Insn { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW },
        None,
    ));
    let deny_idx = prog.len();
    prog.push((
        Insn { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO | EPERM },
        None,
    ));

    prog.iter()
        .enumerate()
        .map(|(i, (insn, mark))| {
            let mut insn = *insn;
            if let Some(mark) = mark {
                let off = (deny_idx - i - 1) as u8;
                match mark {
                    DenyOn::True => insn.jt = off,
                    DenyOn::False => insn.jf = off,
                }
            }
            insn
        })
        .collect()
}

/// Serialize the filter in the layout bubblewrap expects: an array of
/// `struct sock_filter` (u16 code, u8 jt, u8 jf, u32 k), native endian.
pub fn filter_bytes() -> Vec<u8> {
    #[cfg(target_os = "linux")]
    {
        #[cfg(target_arch = "x86_64")]
        let reject_x32 = true;
        #[cfg(not(target_arch = "x86_64"))]
        let reject_x32 = false;

        let prog = build_program(&denied_syscalls(), AUDIT_ARCH, reject_x32);
        let mut out = Vec::with_capacity(prog.len() * 8);
        for i in prog {
            out.extend_from_slice(&i.code.to_ne_bytes());
            out.push(i.jt);
            out.push(i.jf);
            out.extend_from_slice(&i.k.to_ne_bytes());
        }
        out
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// Whether this architecture has a filter definition.
pub fn supported() -> bool {
    cfg!(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tiny BPF interpreter covering the opcodes this filter uses.
    fn run(prog: &[Insn], arch: u32, nr: u32) -> u32 {
        let mut acc = 0u32;
        let mut pc = 0usize;
        loop {
            let i = prog[pc];
            pc += 1;
            match i.code {
                BPF_LD_W_ABS => acc = if i.k == OFFSET_ARCH { arch } else { nr },
                BPF_JEQ_K => pc += if acc == i.k { i.jt } else { i.jf } as usize,
                BPF_JSET_K => pc += if acc & i.k != 0 { i.jt } else { i.jf } as usize,
                BPF_RET_K => return i.k,
                other => panic!("unexpected opcode {other:#x}"),
            }
        }
    }

    const DENY: u32 = SECCOMP_RET_ERRNO | EPERM;

    #[test]
    fn denied_syscall_returns_eperm() {
        let prog = build_program(&[101, 165], 0xAA, false);
        assert_eq!(run(&prog, 0xAA, 101), DENY);
        assert_eq!(run(&prog, 0xAA, 165), DENY);
    }

    #[test]
    fn other_syscalls_are_allowed() {
        let prog = build_program(&[101, 165], 0xAA, false);
        assert_eq!(run(&prog, 0xAA, 0), SECCOMP_RET_ALLOW);
        assert_eq!(run(&prog, 0xAA, 102), SECCOMP_RET_ALLOW);
    }

    #[test]
    fn foreign_arch_is_denied() {
        let prog = build_program(&[101], 0xAA, false);
        assert_eq!(run(&prog, 0xBB, 0), DENY);
    }

    #[test]
    fn x32_bit_is_denied_when_requested() {
        let prog = build_program(&[101], 0xAA, true);
        assert_eq!(run(&prog, 0xAA, 0x4000_0000), DENY);
        assert_eq!(run(&prog, 0xAA, 0x4000_0001), DENY);
        assert_eq!(run(&prog, 0xAA, 1), SECCOMP_RET_ALLOW);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn real_filter_denies_ptrace_and_allows_read() {
        if !supported() {
            return;
        }
        let bytes = filter_bytes();
        assert_eq!(bytes.len() % 8, 0);
        let prog: Vec<Insn> = bytes
            .chunks(8)
            .map(|c| Insn {
                code: u16::from_ne_bytes([c[0], c[1]]),
                jt: c[2],
                jf: c[3],
                k: u32::from_ne_bytes([c[4], c[5], c[6], c[7]]),
            })
            .collect();
        assert_eq!(run(&prog, AUDIT_ARCH, libc::SYS_ptrace as u32), DENY);
        assert_eq!(run(&prog, AUDIT_ARCH, libc::SYS_mount as u32), DENY);
        assert_eq!(run(&prog, AUDIT_ARCH, libc::SYS_bpf as u32), DENY);
        assert_eq!(
            run(&prog, AUDIT_ARCH, libc::SYS_read as u32),
            SECCOMP_RET_ALLOW
        );
    }
}
