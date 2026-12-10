use serde_json::{json, Value};

use crate::i18n::{texts, Lang, Texts};

const PAGE: &str = include_str!("web_page.html");

pub fn render(boot: &Value) -> String {
    let json = serde_json::to_string(boot)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c");
    let lang = boot.get("lang").and_then(|v| v.as_str()).unwrap_or("ru");
    PAGE.replace("%%LANG%%", lang).replace("/*BOOT*/", &json)
}

pub fn strings_json(lang: Lang) -> Value {
    let t = texts(lang);
    t_json(t)
}

fn t_json(t: &Texts) -> Value {
    json!({
        "send": t.web_send,
        "receive": t.web_receive,
        "pick": t.web_pick,
        "sendHint": t.web_send_hint,
        "receiveHint": t.web_receive_hint,
        "emptyReceive": t.web_empty_receive,
        "download": t.web_download,
        "downloadAll": t.web_download_all,
        "pairTitle": t.web_pair_title,
        "pairBody": t.web_pair_body,
        "pairButton": t.web_pair_button,
        "badCode": t.web_bad_code,
        "rate": t.web_rate,
        "expired": t.web_expired,
        "used": t.web_used,
        "failed": t.web_failed,
        "sent": t.web_sent,
        "helpTitle": t.web_help_title,
        "large": t.web_large,
        "shortcut": t.web_shortcut,
        "codePh": t.web_code_ph,
        "wifi": t.wifi,
        "copyAddress": t.copy_address,
        "copyToken": t.copy_token,
        "steps": t.steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_has_no_remote_assets() {
        assert!(!PAGE.contains("googleapis"));
        assert!(!PAGE.contains("cdn."));
        assert!(PAGE.contains("/*BOOT*/"));
        let html =
            render(&json!({"lang":"ru","mode":"pair","name":"PC","t": t_json(texts(Lang::Ru))}));
        assert!(html.contains("Подключить iPhone"));
        assert!(html.contains("<script>"));
        assert!(!html.contains("googleapis"));
    }
}
