use anyhow::Result;
use lettre::{
    message::header::ContentType,
    transport::smtp::authentication::Credentials,
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};

use crate::db::SystemSettings;

pub async fn send_verification_email(
    settings: &SystemSettings,
    to_email: &str,
    code: &str,
    purpose: &str,
) -> Result<()> {
    if settings.smtp_host.trim().is_empty() || settings.smtp_from.trim().is_empty() {
        anyhow::bail!("SMTP 尚未配置，请先在服务端面板完善发信参数");
    }

    let subject = match purpose {
        "reset" => "墨连 (MoLian) 密码重置验证码",
        "invite" => "墨连 (MoLian) 网络邀请验证码",
        "test" => "墨连 (MoLian) SMTP 测试邮件",
        _ => "墨连 (MoLian) 注册邮箱验证码",
    };

    let body = format!(
        "您好，\n\n您的墨连 (MoLian) 验证码为：{}\n\n该验证码 10 分钟内有效，请勿泄露给他人。\n如果这不是您的操作，请忽略此邮件。\n",
        code
    );

    let email = Message::builder()
        .from(settings.smtp_from.parse()?)
        .to(to_email.parse()?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body)?;

    let port = u16::try_from(settings.smtp_port).unwrap_or(465);
    let mut builder = if settings.smtp_tls && port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&settings.smtp_host)?
    } else if settings.smtp_tls {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&settings.smtp_host)?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&settings.smtp_host)
    };

    builder = builder.port(port);
    if !settings.smtp_username.trim().is_empty() {
        builder = builder.credentials(Credentials::new(
            settings.smtp_username.clone(),
            settings.smtp_password.clone(),
        ));
    }

    let mailer = builder.build();
    mailer.send(email).await?;
    Ok(())
}
