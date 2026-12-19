use anyhow::{bail, Result};
use std::process::Command;

use crate::config::{ServerConfig, ServiceCommand};

const SERVICE_NAME: &str = "molian-server";

pub fn handle_service_command(cmd: &ServiceCommand, cfg: &ServerConfig) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        return handle_linux_systemd(cmd, cfg);
    }

    #[cfg(target_os = "windows")]
    {
        return handle_windows_sc(cmd, cfg);
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (cmd, cfg);
        bail!("当前系统暂未内置服务管理命令，请使用前台运行或 launchd/systemd 托管");
    }
}

#[cfg(target_os = "linux")]
fn handle_linux_systemd(cmd: &ServiceCommand, cfg: &ServerConfig) -> Result<()> {
    let unit_path = format!("/etc/systemd/system/{}.service", SERVICE_NAME);
    match cmd {
        ServiceCommand::Install => {
            let exe = std::env::current_exe()?;
            let work_dir = exe
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/opt/molian".to_string());
            let mut args = format!(
                "{} run --mode {} --listen {} --udp-port {} --db {}",
                exe.display(),
                cfg.mode,
                cfg.listen,
                cfg.udp_port,
                cfg.db
            );
            if !cfg.stun_host.trim().is_empty() {
                args.push_str(&format!(" --stun-host {}", cfg.stun_host.trim()));
            }
            let unit = format!(
                "[Unit]\nDescription=MoLian (墨连) P2P Signaling Server\nAfter=network.target\n\n[Service]\nType=simple\nWorkingDirectory={}\nExecStart={}\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
                work_dir, args
            );
            std::fs::write(&unit_path, unit)?;
            run_cmd("systemctl", &["daemon-reload"])?;
            run_cmd("systemctl", &["enable", "--now", SERVICE_NAME])?;
            println!("已安装并启动服务 {} ({})", SERVICE_NAME, unit_path);
            println!("查看初始化 Token: journalctl -u {} -n 30 --no-pager", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Uninstall => {
            let _ = run_cmd("systemctl", &["disable", "--now", SERVICE_NAME]);
            let _ = std::fs::remove_file(&unit_path);
            let _ = run_cmd("systemctl", &["daemon-reload"]);
            println!("已卸载服务 {}", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Start => {
            run_cmd("systemctl", &["start", SERVICE_NAME])?;
            println!("已启动 {}", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Stop => {
            run_cmd("systemctl", &["stop", SERVICE_NAME])?;
            println!("已停止 {}", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Restart => {
            run_cmd("systemctl", &["restart", SERVICE_NAME])?;
            println!("已重启 {}", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Status => {
            let _ = Command::new("systemctl")
                .args(["status", SERVICE_NAME, "--no-pager"])
                .status();
            Ok(())
        }
        ServiceCommand::Run => Ok(()),
    }
}

#[cfg(target_os = "windows")]
fn handle_windows_sc(cmd: &ServiceCommand, cfg: &ServerConfig) -> Result<()> {
    match cmd {
        ServiceCommand::Install => {
            let exe = std::env::current_exe()?;
            let mut bin_path = format!(
                "\"{}\" run --mode {} --listen {} --udp-port {} --db {}",
                exe.display(),
                cfg.mode,
                cfg.listen,
                cfg.udp_port,
                cfg.db
            );
            if !cfg.stun_host.trim().is_empty() {
                bin_path.push_str(&format!(" --stun-host {}", cfg.stun_host.trim()));
            }
            println!("提示：Windows 原生服务建议使用 NSSM 或以管理员权限执行：");
            println!("  sc create {} binPath= \"{}\" start= auto", SERVICE_NAME, bin_path);
            println!("  sc start {}", SERVICE_NAME);
            Ok(())
        }
        ServiceCommand::Uninstall => run_cmd("sc", &["delete", SERVICE_NAME]),
        ServiceCommand::Start => run_cmd("sc", &["start", SERVICE_NAME]),
        ServiceCommand::Stop => run_cmd("sc", &["stop", SERVICE_NAME]),
        ServiceCommand::Restart => {
            let _ = run_cmd("sc", &["stop", SERVICE_NAME]);
            run_cmd("sc", &["start", SERVICE_NAME])
        }
        ServiceCommand::Status => {
            let _ = Command::new("sc").args(["query", SERVICE_NAME]).status();
            Ok(())
        }
        ServiceCommand::Run => Ok(()),
    }
}

fn run_cmd(prog: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(prog).args(args).status()?;
    if !status.success() {
        bail!("命令执行失败: {} {:?}", prog, args);
    }
    Ok(())
}
