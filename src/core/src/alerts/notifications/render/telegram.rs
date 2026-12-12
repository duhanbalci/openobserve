// Copyright 2026 OpenObserve Inc.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//! Telegram Bot API `sendMessage` renderer. Fork addition (2026-12-12), not part of upstream.
//!
//! The destination's URL is `https://api.telegram.org/bot<token>/sendMessage`; the chat and the
//! optional forum topic come from the destination's metadata (`chat_id`, `message_thread_id`).
//! Text is sent with `parse_mode: HTML`, where only `<`, `>` and `&` need escaping, and links go
//! out as URL buttons under the message (<https://core.telegram.org/bots/api#sendmessage>).

use config::meta::destinations::{DestinationType, Template, TemplateKind};
use serde_json::{Value, json};

use super::{clamp, dispatchable_url};
use crate::alerts::notifications::{
    NotificationContext,
    format::{ChannelFormat, derive_channel_format},
    org_default::compiled_fallback,
    resolve::RenderedContent,
};

/// Destination metadata key of the target chat: a numeric id or `@channelusername`.
pub const CHAT_ID_KEY: &str = "chat_id";
/// Destination metadata key of the forum topic the message goes to; optional.
pub const THREAD_ID_KEY: &str = "message_thread_id";

/// `sendMessage` accepts 1-4096 characters of text, counted after entity parsing.
const TEXT_MAX: usize = 4096;
const TITLE_MAX: usize = 256;
const FIELD_MAX: usize = 300;
const MAX_FIELDS: usize = 20;
const ROWS_MAX: usize = 1000;
const MAX_BUTTONS: usize = 8;
const LINK_LINE_MAX: usize = 400;
const BUTTON_LABEL_MAX: usize = 64;
/// Sent when a template leaves the title, body, fields and rows all empty.
const EMPTY_TEXT: &str = "OpenObserve notification";

/// Replaces the three characters Telegram's HTML mode reads as markup.
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// The built-in card, when `template` is the unchanged shipped `prebuilt_telegram`.
///
/// A prebuilt destination references `prebuilt_<type>`, a raw JSON body that alerts send as
/// written. For Telegram that body would skip this renderer and its length and escaping rules, so
/// the shipped body stands for the built-in card instead. A template a user wrote is left alone.
pub fn card_for_shipped_template(
    org_id: &str,
    dest_type: &DestinationType,
    template: &Template,
) -> Option<Template> {
    let shipped = derive_channel_format(dest_type) == ChannelFormat::Telegram
        && template.kind == TemplateKind::Custom
        && config::prebuilt_loader::is_shipped_prebuilt_body(&template.name, &template.body);
    shipped.then(|| compiled_fallback(org_id))
}

/// Whether Telegram takes the URL's host for a button: a domain name with a dot in it.
fn has_public_host(url: &str) -> bool {
    match url::Url::parse(url).ok().as_ref().and_then(|u| u.host()) {
        Some(url::Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain.contains('.') && !domain.ends_with(".localhost")
        }
        _ => false,
    }
}

fn rows_text(c: &RenderedContent) -> String {
    if let Some(lines) = &c.row_lines {
        return lines.join("\n");
    }
    c.rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn metadata<'a>(ctx: &'a NotificationContext, key: &str) -> Option<&'a str> {
    ctx.metadata
        .iter()
        .find(|(k, v)| k == key && !v.trim().is_empty())
        .map(|(_, v)| v.trim())
}

pub fn render_telegram(c: &RenderedContent, ctx: &NotificationContext) -> Value {
    // Each part is cut as plain text first, so the 4096 limit is kept on what Telegram counts
    // (the text after entity parsing) and a cut never lands inside a tag or an entity.
    let mut left = TEXT_MAX;
    let mut parts: Vec<String> = Vec::new();
    let take = |text: &str, max: usize, left: &mut usize| -> Option<String> {
        let text = text.trim();
        // Two characters are kept for the blank line between parts.
        if text.is_empty() || *left <= 2 {
            return None;
        }
        let cut = clamp(text, max.min(*left - 2));
        *left -= cut.chars().count() + 2;
        Some(cut)
    };

    if let Some(title) = take(&c.title, TITLE_MAX, &mut left) {
        parts.push(format!("<b>{}</b>", escape_html(&title)));
    }
    // Fields and rows are short facts; they are reserved before the free-text body.
    let mut fields = Vec::new();
    for (label, value) in c.fields.iter().take(MAX_FIELDS) {
        let line = format!("{}: {}", label.trim(), value.trim());
        if let Some(line) = take(&line, FIELD_MAX, &mut left) {
            let (label, value) = line.split_once(": ").unwrap_or((&line, ""));
            fields.push(format!(
                "<b>{}:</b> {}",
                escape_html(label),
                escape_html(value)
            ));
            // Field lines are joined by one newline, not a blank line.
            left += 1;
        }
    }
    // Telegram answers 400 to the whole message for a button whose host it does not take as
    // public (`localhost`, an address, a bare service name), so such a link is written as text.
    let (buttons, written): (Vec<_>, Vec<_>) = c
        .links
        .iter()
        .filter_map(|link| dispatchable_url(&link.url).map(|url| (link, url)))
        .partition(|(_, url)| has_public_host(url));
    let mut link_lines = Vec::new();
    for (link, url) in written {
        let line = format!("{}: {url}", link.display_label().trim());
        if let Some(line) = take(&line, LINK_LINE_MAX, &mut left) {
            link_lines.push(escape_html(&line));
            left += 1;
        }
    }
    let rows = take(&rows_text(c), ROWS_MAX, &mut left);
    if let Some(body) = take(&c.body_markdown, TEXT_MAX, &mut left) {
        parts.push(escape_html(&body));
    }
    if !fields.is_empty() {
        parts.push(fields.join("\n"));
    }
    if let Some(rows) = rows {
        parts.push(format!("<pre>{}</pre>", escape_html(&rows)));
    }
    if !link_lines.is_empty() {
        parts.push(link_lines.join("\n"));
    }
    if parts.is_empty() {
        parts.push(EMPTY_TEXT.to_string());
    }

    let mut message = json!({
        "text": parts.join("\n\n"),
        "parse_mode": "HTML",
    });
    if let Some(chat_id) = metadata(ctx, CHAT_ID_KEY) {
        // A numeric id goes out as a number; `@channelusername` stays a string.
        message["chat_id"] = match chat_id.parse::<i64>() {
            Ok(id) => json!(id),
            Err(_) => json!(chat_id),
        };
    }
    if let Some(thread_id) = metadata(ctx, THREAD_ID_KEY).and_then(|v| v.parse::<i64>().ok()) {
        message["message_thread_id"] = json!(thread_id);
    }

    // One button per row keeps long labels readable.
    let buttons: Vec<Value> = buttons
        .into_iter()
        .take(MAX_BUTTONS)
        .map(|(link, url)| {
            json!([{ "text": clamp(link.display_label(), BUTTON_LABEL_MAX), "url": url }])
        })
        .collect();
    if !buttons.is_empty() {
        message["reply_markup"] = json!({ "inline_keyboard": buttons });
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::notifications::resolve::{Link, LinkRole};

    fn content() -> RenderedContent {
        RenderedContent {
            title: "🔴 CPU high firing".into(),
            body_markdown: "Load is above the limit".into(),
            fields: vec![
                ("Stream".into(), "app".into()),
                ("Value".into(), "92.5".into()),
            ],
            links: vec![Link {
                label: "View logs".into(),
                url: "https://o2.example/short/abc".into(),
                role: LinkRole::Primary,
                reserved: true,
            }],
            rows: vec![vec![
                ("host".into(), "web-1".into()),
                ("cpu".into(), "92.5".into()),
            ]],
            row_lines: None,
            severity: None,
            unknown_variables: vec![],
        }
    }

    fn ctx(meta: &[(&str, &str)]) -> NotificationContext {
        NotificationContext {
            metadata: meta
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    /// What Telegram counts against the limit: the text with tags removed and entities decoded.
    fn visible_len(html: &str) -> usize {
        let mut plain = String::new();
        let mut in_tag = false;
        for ch in html.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => plain.push(ch),
                _ => {}
            }
        }
        plain
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
            .chars()
            .count()
    }

    #[test]
    fn a_numeric_chat_id_is_sent_as_a_number() {
        let v = render_telegram(&content(), &ctx(&[("chat_id", "-1001234567890")]));
        assert_eq!(v["chat_id"], json!(-1001234567890i64));
    }

    #[test]
    fn a_channel_username_is_sent_as_text() {
        let v = render_telegram(&content(), &ctx(&[("chat_id", "@korzio_alerts")]));
        assert_eq!(v["chat_id"], json!("@korzio_alerts"));
    }

    #[test]
    fn the_topic_is_sent_only_when_the_destination_names_one() {
        let without = render_telegram(&content(), &ctx(&[("chat_id", "1")]));
        assert!(without.get("message_thread_id").is_none());
        let with = render_telegram(
            &content(),
            &ctx(&[("chat_id", "1"), ("message_thread_id", "42")]),
        );
        assert_eq!(with["message_thread_id"], json!(42));
    }

    #[test]
    fn the_message_is_html_with_the_title_in_bold_and_every_fact_present() {
        let v = render_telegram(&content(), &ctx(&[("chat_id", "1")]));
        assert_eq!(v["parse_mode"], "HTML");
        let text = v["text"].as_str().unwrap();
        assert!(text.starts_with("<b>🔴 CPU high firing</b>"), "{text}");
        assert!(text.contains("Load is above the limit"), "{text}");
        assert!(text.contains("<b>Stream:</b> app"), "{text}");
        assert!(text.contains("<b>Value:</b> 92.5"), "{text}");
        assert!(text.contains("host: web-1 · cpu: 92.5"), "{text}");
    }

    #[test]
    fn markup_characters_in_values_are_escaped() {
        let mut c = content();
        c.title = "a <b> & c > d".into();
        c.body_markdown = "<script>alert(1)</script>".into();
        c.fields = vec![("k<".into(), "v&".into())];
        c.rows = vec![vec![("x".into(), "<y>".into())]];
        let text = render_telegram(&c, &ctx(&[]))["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("a &lt;b&gt; &amp; c &gt; d"), "{text}");
        assert!(
            text.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "{text}"
        );
        assert!(text.contains("<b>k&lt;:</b> v&amp;"), "{text}");
        assert!(text.contains("x: &lt;y&gt;"), "{text}");
        assert!(!text.contains("<script>"), "{text}");
    }

    #[test]
    fn a_long_message_stays_within_the_limit_and_keeps_title_and_fields() {
        let mut c = content();
        c.body_markdown = "<&>".repeat(5000);
        c.rows = (0..500)
            .map(|i| vec![("host".to_string(), format!("web-{i}"))])
            .collect();
        let text = render_telegram(&c, &ctx(&[]))["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(visible_len(&text) <= 4096, "{}", visible_len(&text));
        assert!(visible_len(&text) > 3500, "{}", visible_len(&text));
        assert!(text.starts_with("<b>🔴 CPU high firing</b>"));
        assert!(text.contains("<b>Stream:</b> app"));
        // A cut never leaves half an entity behind.
        assert!(
            !text
                .replace("&lt;", "")
                .replace("&gt;", "")
                .replace("&amp;", "")
                .contains('&')
        );
    }

    #[test]
    fn links_become_url_buttons_one_per_row() {
        let mut c = content();
        c.links
            .push(Link::authored("Runbook", "https://rb.example/x"));
        let v = render_telegram(&c, &ctx(&[]));
        assert_eq!(
            v["reply_markup"]["inline_keyboard"],
            json!([
                [{ "text": "View logs", "url": "https://o2.example/short/abc" }],
                [{ "text": "Runbook", "url": "https://rb.example/x" }],
            ])
        );
    }

    #[test]
    fn a_link_telegram_cannot_open_is_dropped_and_no_empty_keyboard_is_sent() {
        let mut c = content();
        c.links = vec![
            Link::authored("bad", "javascript:alert(1)"),
            Link::authored("relative", "/web/alerts"),
            Link::authored("empty", ""),
        ];
        let v = render_telegram(&c, &ctx(&[]));
        assert!(v.get("reply_markup").is_none(), "{v}");
    }

    #[test]
    fn a_link_without_a_label_reads_the_default_label() {
        let mut c = content();
        c.links = vec![Link::authored("", "https://o2.example/a")];
        let v = render_telegram(&c, &ctx(&[]));
        assert_eq!(
            v["reply_markup"]["inline_keyboard"][0][0]["text"],
            "View in OpenObserve"
        );
    }

    #[test]
    fn an_empty_template_still_sends_text() {
        let c = RenderedContent {
            title: " ".into(),
            body_markdown: String::new(),
            fields: vec![],
            links: vec![],
            rows: vec![],
            row_lines: None,
            severity: None,
            unknown_variables: vec![],
        };
        let v = render_telegram(&c, &ctx(&[]));
        assert!(!v["text"].as_str().unwrap().trim().is_empty());
    }

    #[test]
    fn formatted_row_lines_replace_the_column_listing() {
        let mut c = content();
        c.row_lines = Some(vec!["web-1 at 92.5%".into()]);
        let text = render_telegram(&c, &ctx(&[]))["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("<pre>web-1 at 92.5%</pre>"), "{text}");
        assert!(!text.contains("host: web-1"), "{text}");
    }

    fn telegram_destination() -> DestinationType {
        DestinationType::Http(config::meta::destinations::Endpoint {
            url: "https://api.telegram.org/bot1:x/sendMessage".into(),
            destination_type: Some("telegram".into()),
            ..Default::default()
        })
    }

    fn shipped_template() -> Template {
        config::prebuilt_loader::get_prebuilt_template("telegram")
            .expect("the catalog ships a Telegram template")
    }

    #[test]
    fn the_shipped_telegram_template_is_sent_as_the_built_in_card() {
        let card = card_for_shipped_template("acme", &telegram_destination(), &shipped_template())
            .expect("the shipped body stands for the card");
        assert_eq!(card.kind, TemplateKind::Content);
        assert_eq!(card.org_id, "acme");
    }

    #[test]
    fn a_template_a_user_wrote_is_sent_as_written() {
        let mut own = shipped_template();
        own.name = "my_telegram".into();
        assert!(card_for_shipped_template("acme", &telegram_destination(), &own).is_none());
        let mut edited = shipped_template();
        edited.body.push(' ');
        assert!(card_for_shipped_template("acme", &telegram_destination(), &edited).is_none());
    }

    #[test]
    fn other_channels_keep_their_shipped_templates() {
        let discord = DestinationType::Http(config::meta::destinations::Endpoint {
            url: "https://discord.com/api/webhooks/1/x".into(),
            destination_type: Some("discord".into()),
            ..Default::default()
        });
        let template = config::prebuilt_loader::get_prebuilt_template("discord").unwrap();
        assert!(card_for_shipped_template("acme", &discord, &template).is_none());
        // The Telegram body on another channel is not this module's business either.
        assert!(card_for_shipped_template("acme", &discord, &shipped_template()).is_none());
    }

    #[test]
    fn a_telegram_destination_is_rendered_by_this_channel() {
        assert_eq!(
            derive_channel_format(&telegram_destination()),
            ChannelFormat::Telegram
        );
        assert_eq!(ChannelFormat::Telegram.wire_name(), "telegram");
        assert_eq!(ChannelFormat::Telegram.channel_family(), "telegram");
    }

    #[test]
    fn a_link_to_a_host_telegram_refuses_as_a_button_is_written_into_the_text() {
        let mut c = content();
        c.links = vec![
            Link::authored(
                "Local",
                "http://localhost:5180/web/short/abc?org_identifier=default",
            ),
            Link::authored("By address", "http://10.0.0.5:5080/web/x"),
            Link::authored("Internal", "http://openobserve:5080/web/x"),
            Link::authored("Public", "https://o2.example.com/web/x"),
        ];
        let v = render_telegram(&c, &ctx(&[]));
        assert_eq!(
            v["reply_markup"]["inline_keyboard"],
            json!([[{ "text": "Public", "url": "https://o2.example.com/web/x" }]])
        );
        let text = v["text"].as_str().unwrap();
        assert!(
            text.contains("Local: http://localhost:5180/web/short/abc?org_identifier=default"),
            "{text}"
        );
        assert!(
            text.contains("By address: http://10.0.0.5:5080/web/x"),
            "{text}"
        );
        assert!(
            text.contains("Internal: http://openobserve:5080/web/x"),
            "{text}"
        );
        assert!(!text.contains("o2.example.com"), "{text}");
    }

    #[test]
    fn only_local_links_send_no_keyboard_at_all() {
        let mut c = content();
        c.links = vec![Link::authored("Local", "http://localhost:5180/a")];
        let v = render_telegram(&c, &ctx(&[]));
        assert!(v.get("reply_markup").is_none(), "{v}");
    }
}
