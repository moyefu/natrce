use anyhow::{bail, Result};
use std::process::Command;

use crate::{Args, ClientCommand};

const SERVICE_NAME: &str = "molian-client";
#[cfg(target_os = "windows")]
const TASK_NAME: &str = "MoLianClient";

pub fn handle_service_command(cmd: &ClientCommand, args: &Args) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        return handle_linux_systemd(cmd, args);
    }

    #[cfg(target_os = "windows")]
    {
        return handle_windows_schtasks(cmd, args);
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
            if let Some(ref acc) = args.account {
                exec.push_str(&format!(" --account {}", acc));
            }
            if let Some(ref pwd) = args.password {
                exec.push_str(&format!(" --password {}", pwd));
            }
            if args.auto_host {
                exec.push_str(&format!(
                    " --auto-host --room-name \"{}\" --room-mode {} --cidr {}",
                    args.room_name, args.room_mode, args.cidr
                ));
                if let Some(ref pin) = args.room_pin {
                    exec.push_str(&format!(" --room-pin {}", pin));
                }
            }
            let unit = format!(
                "[Unit]\nDescription=MoLian (墨连) P2P Client\nAfter=network-online.target\n\n[Service]\nType=simple\nExecStart={}\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
                exec
            );
            std::fs::write(&unit_path, unit)?;
            run_cmd("systemctl", &["daemon-reload"])?;
            run_cmd("systemctl", &["enable", "--now", SERVICE_NAME])?;
            println!("已安装并启动开机自启服务 {} ({})", SERVICE_NAME, unit_path);
            Ok(())
        }
        ClientCommand::Uninstall => {
            let _ = run_cmd("systemctl", &["disable", "--now", SERVICE_NAME]);
            let _ = std::fs::remove_file(&unit_path);
            let _ = run_cmd("systemctl", &["daemon-reload"]);
            println!("已卸载开机自启服务 {}", SERVICE_NAME);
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
        _ => Ok(()),
    }
}

#[cfg(target_os = "windows")]
fn handle_windows_schtasks(cmd: &ClientCommand, args: &Args) -> Result<()> {
    match cmd {
        ClientCommand::Install => {
            let exe = std::env::current_exe()?;
            let mut tr = format!(
                "\"{}\" run --server {} --ui-listen {}",
                exe.display(),
                args.server,
                args.ui_listen
            );
            if !args.stun.trim().is_empty() {
                tr.push_str(&format!(" --stun {}", args.stun.trim()));
            }
            if let Some(ref pw) = args.ui_password {
                tr.push_str(&format!(" --ui-password {}", pw));
            }
            if let Some(ref acc) = args.account {
                tr.push_str(&format!(" --account {}", acc));
            }
            if let Some(ref pwd) = args.password {
                tr.push_str(&format!(" --password {}", pwd));
            }
            if args.auto_host {
                tr.push_str(&format!(
                    " --auto-host --room-name \"{}\" --room-mode {} --cidr {}",
                    args.room_name, args.room_mode, args.cidr
                ));
                if let Some(ref pin) = args.room_pin {
                    tr.push_str(&format!(" --room-pin {}", pin));
                }
            }
            run_cmd(
                "schtasks",
                &[
                    "/Create", "/TN", TASK_NAME, "/SC", "ONSTART", "/RL", "HIGHEST", "/F", "/TR",
                    &tr,
                ],
            )?;
            let _ = Command::new("schtasks").args(["/Run", "/TN", TASK_NAME]).status();
            println!("已创建 Windows 开机自启计划任务 {} 并尝试启动", TASK_NAME);
            Ok(())
        }
        ClientCommand::Uninstall => {
            let _ = Command::new("schtasks").args(["/End", "/TN", TASK_NAME]).status();
            run_cmd("schtasks", &["/Delete", "/TN", TASK_NAME, "/F"])?;
            println!("已卸载 Windows 计划任务 {}", TASK_NAME);
            Ok(())
        }
        ClientCommand::Start => run_cmd("schtasks", &["/Run", "/TN", TASK_NAME]),
        ClientCommand::Stop => run_cmd("schtasks", &["/End", "/TN", TASK_NAME]),
        ClientCommand::Restart => {
            let _ = Command::new("schtasks").args(["/End", "/TN", TASK_NAME]).status();
            run_cmd("schtasks", &["/Run", "/TN", TASK_NAME])
        }
        ClientCommand::Status => {
            let _ = Command::new("schtasks")
                .args(["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
                .status();
            Ok(())
        }
        _ => Ok(()),
    }
}

fn run_cmd(prog: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(prog).args(args).status()?;
    if !status.success() {
        bail!("命令执行失败: {} {:?}", prog, args);
    }
    Ok(())
}
