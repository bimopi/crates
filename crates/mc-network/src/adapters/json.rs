use crate::domain::ServerStatus;
use crate::ports::JsonEncoder;

pub struct StdJsonEncoder;

impl JsonEncoder for StdJsonEncoder {
    fn status(&self, status: &ServerStatus) -> String {
        let mut fields = vec![format!(
            "\"description\":{{\"text\":{}}}",
            quote(&status.description)
        )];
        if let Some(players) = &status.players {
            let sample: Vec<String> = players
                .sample
                .iter()
                .map(|(name, id)| {
                    let hex = format!("{:032x}", u128::from_be_bytes(id.to_be_bytes()));
                    format!(
                        "{{\"name\":{},\"id\":\"{}-{}-{}-{}-{}\"}}",
                        quote(name),
                        &hex[0..8],
                        &hex[8..12],
                        &hex[12..16],
                        &hex[16..20],
                        &hex[20..32]
                    )
                })
                .collect();
            let sample = if sample.is_empty() {
                String::new()
            } else {
                format!(",\"sample\":[{}]", sample.join(","))
            };
            fields.push(format!(
                "\"players\":{{\"max\":{},\"online\":{}{sample}}}",
                players.max, players.online
            ));
        }
        if let Some(version) = &status.version {
            fields.push(format!(
                "\"version\":{{\"name\":{},\"protocol\":{}}}",
                quote(&version.name),
                version.protocol
            ));
        }
        if let Some(favicon) = &status.favicon {
            fields.push(format!("\"favicon\":{}", quote(favicon)));
        }
        fields.push(format!(
            "\"enforcesSecureChat\":{}",
            status.enforces_secure_chat
        ));
        format!("{{{}}}", fields.join(","))
    }

    fn text_component(&self, text: &str) -> String {
        format!("{{\"text\":{}}}", quote(text))
    }
}

fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
