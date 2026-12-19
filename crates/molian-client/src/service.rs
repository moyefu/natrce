use anyhow::{bail, Result};
use std::process::Command;

use crate::{Args, ClientCommand};

const SERVICE_NAME: &str = "molian-client";

pub fn handle_service_command(cmd: &ClientCommand, args: &Args) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        return handle_linux_systemd(cmd, args);
    }

    #[cfg(target_os = "windows")]
    {
        return handle_windows_sc(cmd, args);
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (cmd, args);
        bail!("当前系统暂未内置服务管理命令，请使用前台运行或系统启动项托管");
    }
}

#[cfg(target_os = "linux")]
fn handle_linux_systemd(cmd: &ClientCommand, args: &Args) -> Result<()> {
    let unit_path = format!("/etc/systemd/system/{}.service", SERVICE_NAME);
    match cmd {
        ClientCommand::Install => {
            let exe = std::env::current_exe()?;
            let mut exec = format!(
                "{} run --server {} --ui-listen {}",
                exe.display(),
                args.server,
                args.ui_listen
            );
            if !args.stun.trim().is_empty() {
                exec.push_str(&format!(" --stun {}", args.stun.trim()));
            }
            if let Some(ref pw) = args.ui_password {
                exec.push_str(&format!(" --ui-password {}", pw));
            }
            let unit = format!(
                "[Unit]\nDescription=MoLian (墨连) P2P Client\nAfter=network-online.target\n\n[Service]\nType=simple\nExecStart={}\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
                exec
            );
            std::fs::write(&unit_path, unit)?;
            run_cmd("systemctl", &["daemon-reload"])?;
            run_cmd("systemctl", &["enable", "--now", SERVICE_NAME])?;
            println!("已安装并启动服务 {} ({})", SERVICE_NAME, unit_path);
            Ok(())
        }
        ClientCommand::Uninstall => {
            let _ = run_cmd("systemctl", &["disable", "--now", SERVICE_NAME]);
            let _ = std::fs::remove_file(&unit_path);
            let _ = run_cmd("systemctl", &["daemon-reload"]);
            println!("已卸载服务 {}", SERVICE_NAME);
            Ok(())
        }
        ClientCommand::Start => run_cmd("systemctl", &["start", SERVICE_NAME]),
        ClientCommand::Stop => run_cmd("systemctl", &["stop", SERVICE_NAME]),
        ClientCommand::Restart => run_cmd("systemctl", &["restart", SERVICE_NAME]),
        ClientCommand::Status => {
            let _ = Command::new("systemctl")
                .args(["status", SERVICE_NAME, "--no-pager"])
                .status();
            Ok(())
        }
        ClientCommand::Run => Ok(()),
    }
}

#[cfg(target_os = "windows")]
fn handle_windows_sc(cmd: &ClientCommand, args: &Args) -> Result<()> {
    match cmd {
        ClientCommand::Install => {
            let exe = std::env::current_exe()?;
            let mut bin_path = format!(
                "\"{}\" run --server {} --ui-listen {}",
                exe.display(),
                args.server,
                args.ui_listen
            );
            if !args.stun.trim().is_empty() {
                bin_path.push_str(&format!(" --stun {}", args.stun.trim()));
            }
            println!("提示：Windows 原生服务建议使用 NSSM 或以管理员权限执行：");
            println!("  sc create {} binPath= \"{}\" start= auto", SERVICE_NAME, bin_path);
            println!("  sc start {}", SERVICE_NAME);
            Ok(())
        }
        ClientCommand::Uninstall => run_cmd("sc", &["delete", SERVICE_NAME]),
        ClientCommand::Start => run_cmd("sc", &["start", SERVICE_NAME]),
        ClientCommand::Stop => run_cmd("sc", &["stop", SERVICE_NAME]),
        ClientCommand::Restart => {
            let _ = run_cmd("sc", &["stop", SERVICE_NAME]);
            run_cmd("sc", &["start", SERVICE_NAME])
        }
        ClientCommand::Status => {
            let _ = Command::new("sc").args(["query", SERVICE_NAME]).status();
            Ok(())
        }
        ClientCommand::Run => Ok(()),
    }
}

fn run_cmd(prog: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(prog).args(args).status()?;
    if !status.success() {
        bail!("命令执行失败: {} {:?}", prog, args);
    }
    Ok(())
}
