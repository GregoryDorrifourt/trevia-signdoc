use super::{Config, Invitation};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn message(
    cfg: &Config,
    email: &str,
    title: &str,
    reference: &str,
    body: &str,
    link: Option<&str>,
) -> Value {
    let (action, text_link, footer) = match link {
        Some(url) => (
            format!(
                r##"<table role="presentation" border="0" cellpadding="0" cellspacing="0" style="margin-bottom:26px"><tr>
<td bgcolor="#5646d6" style="border-radius:26px;mso-padding-alt:14px 22px"><a href="{}" style="display:inline-block;padding:14px 22px;font:bold 15px Arial,Helvetica,sans-serif;text-decoration:none;color:#ffffff">Accéder au document</a></td>
</tr></table>"##,
                escape(url)
            ),
            format!("\n\nAccéder au document : {url}"),
            "Ce lien est personnel. Ne le transférez pas. Un code par SMS vous sera demandé.",
        ),
        None => (
            String::new(),
            String::new(),
            "Conservez cet email et ses pièces jointes.",
        ),
    };
    let signature = include_str!("signature-email.html").replace(
        "cid:trevialab-logo",
        &format!("{}/signature-logo.png", escape(&cfg.origin)),
    );
    let html = format!(
        include_str!("template.html"),
        title = escape(title),
        reference = escape(reference),
        message = escape(body)
            .replace("\r\n", "\n")
            .replace(['\r', '\n'], "<br>"),
        action = action,
        signature = signature,
        footer = footer
    );
    let text = format!(
        "{title} — {reference}\n\n{body}{text_link}\n\n{}\n\n{footer}",
        include_str!("signature.txt").trim()
    );
    json!({"sender":{"name":"Trevia Lab","email":cfg.sender_email},"to":[{"email":email}],
      "htmlContent":html,"textContent":text})
}

pub(super) fn invitation_payload(cfg: &Config, row: &Invitation) -> Value {
    let title = if row.kind == "DEVIS" {
        "Votre devis à signer"
    } else {
        "Votre bon à tirer à valider"
    };
    let mut payload = message(
        cfg,
        &row.email,
        title,
        &row.r#ref,
        &row.message,
        Some(&cfg.link(&row.id)),
    );
    payload["subject"] = json!(format!("Trevia Lab · {} {} à signer", row.kind, row.r#ref));
    payload
}

pub(super) fn confirmation_payload(
    cfg: &Config,
    email: &str,
    kind: &str,
    reference: &str,
    signed: &[u8],
    terms: Option<&[u8]>,
) -> Value {
    let (title, body) = if kind == "DEVIS" {
        ("Votre devis est signé","Bonjour,\n\nVotre accord a bien été enregistré. Vous trouverez en pièces jointes votre devis signé et les CGV acceptées.\n\nMerci pour votre confiance,")
    } else {
        ("Votre bon à tirer est validé","Bonjour,\n\nVotre accord a bien été enregistré. Vous trouverez votre bon à tirer validé en pièce jointe.\n\nMerci pour votre confiance,")
    };
    let mut payload = message(cfg, email, title, reference, body, None);
    payload["subject"] = json!(format!(
        "Trevia Lab · Accord enregistré — {kind} {reference}"
    ));
    let mut attachments =
        vec![json!({"name":"document-accord.pdf","content":STANDARD.encode(signed)})];
    if let Some(cgv) = terms {
        attachments.push(json!({"name":"CGV.pdf","content":STANDARD.encode(cgv)}));
    }
    payload["attachment"] = Value::Array(attachments);
    payload
}
