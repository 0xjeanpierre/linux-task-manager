//! Helper privilegiado do Linux Task Manager, executado com `pkexec`.
//!
//! Lista fechada de operações; tudo o mais é recusado:
//!   linux-task-manager-helper kill   <pid> <TERM|KILL|STOP|CONT>
//!   linux-task-manager-helper renice <pid> <-20..19>
//!
//! Nunca age sobre o PID 1, sobre threads do kernel ou sobre PIDs que não
//! existem. Não usa shell nem lê variáveis de ambiente.

use std::process::ExitCode;

const PF_KTHREAD: u64 = 0x0020_0000;

fn fail(msg: &str) -> ExitCode {
    eprintln!("linux-task-manager-helper: {msg}");
    ExitCode::from(2)
}

/// `flags` de /proc/<pid>/stat (campo 9), lido depois do último ')'.
fn stat_flags(pid: i32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &text[text.rfind(')')? + 1..];
    rest.split_whitespace().nth(6)?.parse().ok()
}

fn parse_pid(arg: &str) -> Result<i32, String> {
    let pid: i32 = arg.parse().map_err(|_| format!("PID inválido: {arg:?}"))?;
    if pid <= 1 {
        return Err("o PID 1 e PIDs não positivos são protegidos".into());
    }
    let flags = stat_flags(pid).ok_or_else(|| format!("o processo {pid} não existe"))?;
    if flags & PF_KTHREAD != 0 {
        return Err(format!("{pid} é uma thread do kernel"));
    }
    Ok(pid)
}

fn errno() -> std::io::Error {
    std::io::Error::last_os_error()
}

fn kill(pid: i32, sig: &str) -> Result<(), String> {
    let signal = match sig {
        "TERM" => libc::SIGTERM,
        "KILL" => libc::SIGKILL,
        "STOP" => libc::SIGSTOP,
        "CONT" => libc::SIGCONT,
        _ => return Err(format!("sinal não permitido: {sig:?}")),
    };
    // SAFETY: chamada de sistema sem ponteiros.
    if unsafe { libc::kill(pid, signal) } != 0 {
        return Err(format!("kill({pid}): {}", errno()));
    }
    Ok(())
}

fn renice(pid: i32, value: &str) -> Result<(), String> {
    let nice: i32 = value.parse().map_err(|_| format!("prioridade inválida: {value:?}"))?;
    if !(-20..=19).contains(&nice) {
        return Err("a prioridade (nice) vai de -20 a 19".into());
    }
    // No Linux a prioridade é por thread: aplica em todas.
    let tids: Vec<u32> = std::fs::read_dir(format!("/proc/{pid}/task"))
        .map_err(|e| format!("/proc/{pid}/task: {e}"))?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    for tid in tids {
        // SAFETY: chamada de sistema sem ponteiros.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice) } != 0 {
            return Err(format!("setpriority({tid}): {}", errno()));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["kill", pid, sig] => parse_pid(pid).and_then(|p| kill(p, sig)),
        ["renice", pid, nice] => parse_pid(pid).and_then(|p| renice(p, nice)),
        _ => Err("uso: linux-task-manager-helper kill <pid> <TERM|KILL|STOP|CONT> | renice <pid> <-20..19>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recusa_entradas_invalidas() {
        assert!(parse_pid("1").is_err());
        assert!(parse_pid("0").is_err());
        assert!(parse_pid("-5").is_err());
        assert!(parse_pid("12; rm -rf /").is_err());
        assert!(parse_pid("2").is_err(), "kthreadd é thread do kernel");
        assert!(parse_pid(&std::process::id().to_string()).is_ok());
        assert!(kill(std::process::id() as i32, "HUP").is_err());
        assert!(renice(std::process::id() as i32, "-21").is_err());
        assert!(renice(std::process::id() as i32, "abc").is_err());
    }
}
