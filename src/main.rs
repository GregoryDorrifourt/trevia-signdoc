use anyhow::{anyhow, Context};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
mod email;
#[cfg(test)]
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{SecondsFormat, Utc};
use email::{confirmation_payload, invitation_payload};
use hmac::{Hmac, Mac};
use lopdf::{
    content::{Content, Operation},
    dictionary, Document, Object, Stream,
};
use rand::{rngs::OsRng, Rng, RngCore};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    FromRow, Sqlite, SqlitePool, Transaction,
};
use std::{collections::HashMap, env, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;

const MAX_PDF: usize = 10 * 1024 * 1024;
const MAX_TERMS: usize = 2 * 1024 * 1024;
const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
const OTP_LIFETIME: i64 = 5 * MINUTE;
const OTP_RESEND: i64 = MINUTE;
const OTP_MAX: i64 = 4;
const SMS_GLOBAL: i64 = 50;
const SMS_PHONE: i64 = 6;
type Result<T> = std::result::Result<T, ApiError>;
#[derive(Debug)]
struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(_: sqlx::Error) -> Self {
        eprintln!("Erreur de stockage SignDoc");
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            "Stockage indisponible. Réessayez plus tard.",
        )
    }
}
fn bad(msg: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg)
}
fn forbidden() -> ApiError {
    ApiError(StatusCode::FORBIDDEN, "Accès refusé.")
}
fn unavailable() -> ApiError {
    ApiError(
        StatusCode::GONE,
        "Invitation indisponible, expirée ou annulée.",
    )
}
fn throttled() -> ApiError {
    ApiError(
        StatusCode::TOO_MANY_REQUESTS,
        "Limite atteinte. Attendez avant de réessayer.",
    )
}
fn conflict(msg: &'static str) -> ApiError {
    ApiError(StatusCode::CONFLICT, msg)
}
fn now() -> i64 {
    Utc::now().timestamp_millis()
}
fn timestamp(ms: i64) -> String {
    chrono::DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}
fn sha(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data.as_ref()))
}
fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
fn secure_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}
fn hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn clean(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= max
        && !s
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
}
fn header_str<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

#[derive(Clone)]
struct Config {
    origin: String,
    key: Vec<u8>,
    admin_hash: String,
    admin_name: String,
    live: bool,
    brevo_key: String,
    sender_email: String,
    bcc_email: Option<String>,
    sms_sender: String,
}
fn parse_bcc(value: Option<&str>) -> anyhow::Result<Option<String>> {
    let Some(email) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let options = email_address::Options::default()
        .with_required_tld()
        .without_display_text()
        .without_domain_literal();
    if email.len() > 254
        || email.chars().any(char::is_control)
        || email_address::EmailAddress::parse_with_options(email, options).is_err()
    {
        return Err(anyhow!("SIGNDOC_BCC_EMAIL invalide"));
    }
    Ok(Some(email.to_owned()))
}

impl Config {
    fn from_env() -> anyhow::Result<Self> {
        let origin = env::var("SIGNDOC_ORIGIN").context("SIGNDOC_ORIGIN manquant")?;
        let url = url::Url::parse(&origin)?;
        if url.origin().ascii_serialization() != origin
            || !(url.scheme() == "https"
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))))
        {
            return Err(anyhow!(
                "SIGNDOC_ORIGIN doit être une origine HTTPS sans slash (HTTP local uniquement)"
            ));
        }
        let admin_hash = env::var("SIGNDOC_ADMIN_HASH").context("SIGNDOC_ADMIN_HASH manquant")?;
        let key = env::var("SIGNDOC_KEY").context("SIGNDOC_KEY manquant")?;
        if !hex64(&key) || !hex64(&admin_hash) {
            return Err(anyhow!(
                "Secrets invalides (64 caractères hexadécimaux minuscules requis)"
            ));
        }
        let live = match env::var("SIGNDOC_MODE")
            .unwrap_or("simulation".into())
            .as_str()
        {
            "simulation" => false,
            "live" => true,
            _ => return Err(anyhow!("Mode inconnu")),
        };
        let brevo_key = env::var("BREVO_API_KEY").unwrap_or_default();
        let sender_email = env::var("BREVO_SENDER_EMAIL").unwrap_or("contact@trevialab.fr".into());
        let sms_sender = env::var("BREVO_SMS_SENDER").unwrap_or("TreviaLab".into());
        if live
            && (url.scheme() != "https"
                || brevo_key.is_empty()
                || !email_address::EmailAddress::is_valid(&sender_email)
                || sms_sender.is_empty()
                || sms_sender.len() > 11
                || !sms_sender.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            return Err(anyhow!("Configuration live incomplète"));
        }
        Ok(Self {
            origin,
            key: hex::decode(key)?,
            admin_hash,
            admin_name: env::var("SIGNDOC_ADMIN_NAME").unwrap_or("Atelier Trevia Lab".into()),
            live,
            brevo_key,
            sender_email,
            bcc_email: match env::var("SIGNDOC_BCC_EMAIL") {
                Ok(value) => parse_bcc(Some(&value))?,
                Err(env::VarError::NotPresent) => None,
                Err(_) => return Err(anyhow!("SIGNDOC_BCC_EMAIL invalide")),
            },
            sms_sender,
        })
    }
    fn mac(&self, domain: &str, data: impl AsRef<[u8]>) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("clé HMAC");
        mac.update(domain.as_bytes());
        mac.update(b"\0");
        mac.update(data.as_ref());
        hex::encode(mac.finalize().into_bytes())
    }
    fn link(&self, id: &str) -> String {
        format!("{}/#{}.{}", self.origin, id, self.mac("invitation:v2", id))
    }
    fn validate_link(&self, token: &str) -> Result<String> {
        let (id, signature) = token.split_once('.').ok_or_else(forbidden)?;
        if !hex64(id) || !hex64(signature) || !secure_eq(&self.mac("invitation:v2", id), signature)
        {
            return Err(forbidden());
        }
        Ok(id.to_owned())
    }
    fn origin(&self, h: &HeaderMap) -> Result<()> {
        if header_str(h, "origin") != self.origin {
            return Err(forbidden());
        }
        Ok(())
    }
    fn admin(&self, h: &HeaderMap) -> Result<()> {
        self.origin(h)?;
        let token = header_str(h, "x-signdoc");
        if !hex64(token) || !secure_eq(&sha(token), &self.admin_hash) {
            return Err(forbidden());
        }
        Ok(())
    }
    fn client(&self, h: &HeaderMap) -> Result<String> {
        self.origin(h)?;
        self.validate_link(header_str(h, "x-signdoc"))
    }
}
#[derive(Clone)]
struct App {
    db: SqlitePool,
    cfg: Arc<Config>,
    http: reqwest::Client,
}
#[derive(FromRow, Debug)]
struct Invitation {
    id: String,
    kind: String,
    r#ref: String,
    email: String,
    phone: String,
    message: String,
    consent: String,
    sha256: String,
    created: i64,
    expires: i64,
    simulation: bool,
    revoked: Option<i64>,
    mail_state: String,
    mailed: Option<i64>,
    otp_hash: Option<String>,
    otp_nonce: Option<String>,
    test_code: Option<String>,
    requested: Option<i64>,
    otp_expires: Option<i64>,
    attempts: i64,
    sends: i64,
    session_hash: Option<String>,
    session_expires: Option<i64>,
    verified: Option<i64>,
    signed_at: Option<i64>,
    receipt: Option<String>,
    terms_hash: Option<String>,
    confirmation_state: Option<String>,
}
const SELECT:&str="SELECT id,kind,ref,email,phone,message,consent,sha256,created,expires,simulation,revoked,mail_state,mailed,otp_hash,otp_nonce,test_code,requested,otp_expires,attempts,sends,session_hash,session_expires,verified,signed_at,receipt,(SELECT sha256 FROM invitation_terms WHERE invitation_id=invitations.id) AS terms_hash,(SELECT state FROM confirmations WHERE invitation_id=invitations.id) AS confirmation_state FROM invitations";
impl Invitation {
    fn status(&self, t: i64) -> &'static str {
        if self.signed_at.is_some() {
            "Signée"
        } else if self.revoked.is_some() {
            "Annulée"
        } else if self.attempts >= 5 {
            "Bloquée"
        } else if self.expires <= t {
            "Expirée"
        } else {
            "En attente"
        }
    }
    fn pending(&self, t: i64) -> Result<()> {
        if self.status(t) != "En attente" {
            return Err(unavailable());
        }
        Ok(())
    }
    fn sms_scopes(&self, phone: &str) -> [(String, i64); 2] {
        let mode = if self.simulation { "sim" } else { "live" };
        [
            (format!("{mode}:sms:global"), SMS_GLOBAL),
            (format!("{mode}:sms:{}", sha(phone)), SMS_PHONE),
        ]
    }
    fn resend_at(&self) -> i64 {
        self.requested.unwrap_or(0) + OTP_RESEND
    }
    async fn otp_state(&self, tx: &mut Transaction<'_, Sqlite>, t: i64) -> Result<Value> {
        let deadline = self.signed_at.map_or(self.expires, |at| at + 7 * DAY);
        let mut next = self.resend_at();
        for (scope, max) in self.sms_scopes(&self.phone) {
            let count: Option<i64> =
                sqlx::query_scalar("SELECT count FROM dispatch_limits WHERE scope=? AND day=?")
                    .bind(scope)
                    .bind(t / DAY)
                    .fetch_optional(&mut **tx)
                    .await?;
            if count.unwrap_or(0) >= max {
                next = next.max((t / DAY + 1) * DAY);
            }
        }
        let remaining = |until: i64| (until - t).max(0);
        let retry = (self.sends < OTP_MAX && next < deadline).then(|| remaining(next));
        Ok(
            json!({"phoneMask":mask_phone(&self.phone),"simulation":self.simulation,"verified":false,"retryMs":retry,
            "validMs":self.otp_expires.map(|until|remaining(until.min(deadline))),
            "lifetimeMs":OTP_LIFETIME}),
        )
    }
    fn may_verify(&self, t: i64) -> Result<()> {
        if let Some(signed) = self.signed_at {
            if self.revoked.is_none() && signed + 7 * DAY > t && self.attempts < 5 {
                return Ok(());
            }
            return Err(unavailable());
        }
        self.pending(t)
    }
    fn session(&self, h: &HeaderMap, t: i64) -> Result<()> {
        if self.revoked.is_some() || self.signed_at.is_none() && self.status(t) != "En attente" {
            return Err(unavailable());
        }
        let token = header_str(h, "x-verification");
        if !hex64(token)
            || self.session_expires.unwrap_or(0) <= t
            || !self
                .session_hash
                .as_ref()
                .is_some_and(|v| secure_eq(v, &sha(token)))
        {
            return Err(forbidden());
        }
        Ok(())
    }
    fn info(&self) -> Value {
        json!({"id":self.id,"type":self.kind,"ref":self.r#ref,"consent":self.consent,"sha256":self.sha256,"created":self.created,"expires":self.expires,"simulation":self.simulation,"status":self.status(now()),"termsSha256":self.terms_hash,"confirmationState":self.confirmation_state})
    }
    fn admin_json(&self, cfg: &Config) -> Value {
        let code = if self.simulation
            && self.otp_expires.unwrap_or(0) > now()
            && self.may_verify(now()).is_ok()
        {
            self.test_code.clone()
        } else {
            None
        };
        let mut v = self.info();
        v.as_object_mut().unwrap().extend(json!({"email":self.email,"phone":self.phone,"message":self.message,"mailed":self.mailed,"mailState":self.mail_state,"link":if self.may_verify(now()).is_ok(){Some(cfg.link(&self.id))}else{None},"testCode":code,"signedAt":self.signed_at}).as_object().unwrap().clone());
        v
    }
}
async fn load(tx: &mut Transaction<'_, Sqlite>, id: &str, live: bool) -> Result<Invitation> {
    sqlx::query_as::<_, Invitation>(&format!("{SELECT} WHERE id=? AND simulation=?"))
        .bind(id)
        .bind(!live)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(unavailable)
}
async fn event(tx: &mut Transaction<'_, Sqlite>, id: &str, act: &str, t: i64) -> Result<()> {
    sqlx::query("INSERT INTO events(invitation_id,at,action) VALUES(?,?,?)")
        .bind(id)
        .bind(t)
        .bind(act)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
async fn reserve(tx: &mut Transaction<'_, Sqlite>, scope: &str, t: i64, max: i64) -> Result<()> {
    let day = t / DAY;
    let result=sqlx::query("INSERT INTO dispatch_limits(scope,day,count) VALUES(?,?,1) ON CONFLICT(scope,day) DO UPDATE SET count=count+1 WHERE count<?").bind(scope).bind(day).bind(max).execute(&mut **tx).await?;
    if result.rows_affected() == 0 {
        return Err(throttled());
    }
    Ok(())
}
async fn open_db(file: &str) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(file)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(&db)
        .await?;
    Ok(db)
}
fn mask_phone(phone: &str) -> Option<String> {
    phone
        .get(phone.len().checked_sub(4)?..)
        .map(|last| format!("****{last}"))
}
fn sms_content(origin: &str, code: &str) -> Result<String> {
    let url = url::Url::parse(origin).map_err(|_| unavailable())?;
    let domain = url.host_str().ok_or_else(unavailable)?;
    let suffix = format!("@{domain} #{code}");
    let message=format!("Trevia Lab : votre code SignDoc est {code}. Valable 5 minutes. Ne le partagez pas.\n\n{suffix}");
    Ok(if message.len() > 160 {
        format!("Trevia Lab : code valable 5 min.\n\n{suffix}")
    } else {
        message
    })
}
fn normalize_phone(raw: &str) -> Option<String> {
    let mut s: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '.' | '-'))
        .collect();
    if s.len() == 10 && (s.starts_with("06") || s.starts_with("07")) {
        s = format!("+33{}", &s[1..]);
    }
    if (9..=16).contains(&s.len())
        && s.starts_with('+')
        && s.as_bytes()[1].is_ascii_digit()
        && s.as_bytes()[1] != b'0'
        && s.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        Some(s)
    } else {
        None
    }
}
fn consent(kind: &str) -> &'static str {
    if kind == "BAT" {
        "Je valide ce bon à tirer et autorise la fabrication selon cette version."
    } else {
        "J’ai pris connaissance du devis et des CGV. J’accepte le prix et la commande avec obligation de paiement. Bon pour accord."
    }
}
fn validate_pdf(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_PDF || !bytes.starts_with(b"%PDF-") {
        return Err(bad("PDF requis, 10 Mio maximum."));
    }
    let doc = Document::load_mem(bytes).map_err(|_| bad("PDF illisible."))?;
    if doc.is_encrypted() || doc.get_pages().is_empty() {
        return Err(bad("PDF chiffré ou sans page non accepté."));
    }
    Ok(())
}
fn text_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' | 'ä' => 'a',
            'ç' => 'c',
            'ù' | 'û' | 'ü' => 'u',
            'ô' | 'ö' => 'o',
            'î' | 'ï' => 'i',
            'É' | 'È' | 'Ê' => 'E',
            'À' | 'Â' => 'A',
            'Ç' => 'C',
            '’' | '‘' => '\'',
            '–' | '—' => '-',
            c if c.is_ascii_graphic() || c == ' ' => c,
            _ => '?',
        })
        .collect()
}
fn signed_copy(bytes: &[u8], row: &Invitation, name: &str, t: i64) -> anyhow::Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes)?;
    let catalog = doc.trailer.get(b"Root")?.as_reference()?;
    let pages = doc
        .get_object(catalog)?
        .as_dict()?
        .get(b"Pages")?
        .as_reference()?;
    let font =
        doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let resources = doc.add_object(dictionary! {"Font"=>dictionary!{"F1"=>font}});
    let mut lines = vec![
        "TREVIA LAB | SignDoc".into(),
        "Releve d'accord electronique".into(),
        "".into(),
        format!("Reference : {} {}", row.kind, row.r#ref),
        format!("Signataire declare : {}", name),
        format!("Date UTC : {}", timestamp(t)),
        format!(
            "Canal : {}",
            if row.simulation {
                "SIMULATION"
            } else {
                "OTP SMS"
            }
        ),
        "".into(),
        row.consent.clone(),
        "".into(),
        "Empreinte SHA-256 du PDF original :".into(),
        row.sha256.clone(),
        "Identifiant de l'accord :".into(),
        row.id.clone(),
        "".into(),
        "Copie annotee ; le PDF original et le releve JSON sont conserves.".into(),
        "Pas de signature numerique PAdES ni d'horodatage tiers.".into(),
    ];
    if let Some(hash) = &row.terms_hash {
        lines.insert(10, format!("CGV acceptees - SHA-256 : {hash}"));
    }
    if row.simulation {
        lines.insert(2, "SIMULATION - SANS ENGAGEMENT".into());
    }
    let mut ops = vec![
        Operation::new("BT", vec![]),
        Operation::new("Tf", vec!["F1".into(), 12.into()]),
        Operation::new("Td", vec![45.into(), 790.into()]),
    ];
    for line in lines {
        let line = text_ascii(&line);
        let chunks: Vec<&[u8]> = if line.is_empty() {
            vec![b""]
        } else {
            line.as_bytes().chunks(77).collect()
        };
        for chunk in chunks {
            ops.push(Operation::new(
                "Tj",
                vec![Object::string_literal(chunk.to_vec())],
            ));
            ops.push(Operation::new("Td", vec![0.into(), (-19).into()]));
        }
    }
    ops.push(Operation::new("ET", vec![]));
    let stream = doc.add_object(Stream::new(
        dictionary! {},
        Content { operations: ops }.encode()?,
    ));
    let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()],"Contents"=>stream,"Resources"=>resources});
    let tree = doc.get_object_mut(pages)?.as_dict_mut()?;
    tree.get_mut(b"Kids")?.as_array_mut()?.push(page.into());
    let count = tree.get(b"Count")?.as_i64()?;
    tree.set("Count", count + 1);
    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}
async fn create(State(a): State<App>, h: HeaderMap, mut multipart: Multipart) -> Result<Response> {
    a.cfg.admin(&h)?;
    let mut fields = HashMap::<String, String>::new();
    let mut pdf = None;
    let mut terms = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| bad("Formulaire invalide."))?
    {
        let name = field.name().unwrap_or("").to_owned();
        if name == "pdf" {
            if pdf.is_some() {
                return Err(bad("Un seul PDF."));
            }
            pdf = Some(
                field
                    .bytes()
                    .await
                    .map_err(|_| bad("PDF invalide."))?
                    .to_vec(),
            );
        } else if name == "terms" {
            if terms.is_some() {
                return Err(bad("Un seul PDF de CGV."));
            }
            let bytes = field
                .bytes()
                .await
                .map_err(|_| bad("CGV invalides."))?
                .to_vec();
            if !bytes.is_empty() {
                terms = Some(bytes);
            }
        } else if matches!(
            name.as_str(),
            "type" | "ref" | "email" | "phone" | "message" | "replace"
        ) {
            let value = field.text().await.map_err(|_| bad("Champ invalide."))?;
            if value.len() > 12_000 || fields.insert(name, value.trim().to_owned()).is_some() {
                return Err(bad("Champ invalide."));
            }
        }
    }
    let get = |key: &str| fields.get(key).map(String::as_str).unwrap_or("");
    let bytes = pdf.ok_or_else(|| bad("PDF requis."))?;
    // Parsing trusted atelier uploads outside of the async runtime.
    let bytes = tokio::task::spawn_blocking(move || {
        validate_pdf(&bytes)?;
        Ok::<_, ApiError>(bytes)
    })
    .await
    .map_err(|_| bad("PDF invalide."))??;
    let (kind, reference, email, message) = (get("type"), get("ref"), get("email"), get("message"));
    let phone = match get("phone") {
        "" => String::new(),
        value => normalize_phone(value).ok_or_else(|| bad("Mobile invalide."))?,
    };
    if !matches!(kind, "DEVIS" | "BAT")
        || !clean(reference, 80)
        || reference.chars().any(char::is_control)
        || email.len() > 254
        || !email_address::EmailAddress::is_valid(email)
        || !clean(message, 3000)
    {
        return Err(bad("Vérifiez les coordonnées, le message et la référence."));
    }
    let terms = if kind == "DEVIS" {
        let terms = terms.ok_or_else(|| bad("Joignez les CGV applicables au devis (PDF)."))?;
        if terms.len() > MAX_TERMS {
            return Err(bad("CGV : 2 Mio maximum."));
        }
        Some(
            tokio::task::spawn_blocking(move || {
                validate_pdf(&terms)?;
                Ok::<_, ApiError>(terms)
            })
            .await
            .map_err(|_| bad("CGV invalides."))??,
        )
    } else {
        if terms.is_some() {
            return Err(bad("Les CGV ne sont pas requises pour un BAT."));
        }
        None
    };
    let key = sha(serde_json::to_vec(&json!([
        !a.cfg.live,
        kind,
        reference.to_uppercase(),
        email.to_lowercase()
    ]))
    .unwrap());
    let t = now();
    let id = random_token();
    let digest = sha(&bytes);
    let mut tx = a.db.begin().await?;
    let old = sqlx::query_as::<_, Invitation>(&format!("{SELECT} WHERE active_key=?"))
        .bind(&key)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(old) = old {
        let pending = old.status(t) == "En attente";
        if pending && get("replace").is_empty() {
            return Ok((
                StatusCode::CONFLICT,
                Json(json!({"error":"Invitation existante.","id":old.id})),
            )
                .into_response());
        }
        if !get("replace").is_empty() && (!pending || get("replace") != old.id) {
            return Err(conflict("L’invitation a changé. Actualisez le suivi."));
        }
        sqlx::query("UPDATE invitations SET active_key=NULL,revoked=CASE WHEN ? THEN ? ELSE revoked END,session_hash=NULL WHERE id=?").bind(pending).bind(t).bind(&old.id).execute(&mut *tx).await?;
        if pending {
            event(&mut tx, &old.id, "replaced", t).await?;
        }
    } else if !get("replace").is_empty() {
        return Err(conflict("Invitation introuvable."));
    }
    sqlx::query("INSERT INTO invitations(id,active_key,kind,ref,email,phone,message,consent,sha256,pdf,created,expires,simulation) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")
      .bind(&id).bind(&key).bind(kind).bind(reference).bind(email).bind(&phone).bind(message).bind(consent(kind)).bind(digest).bind(bytes).bind(t).bind(t+DAY).bind(!a.cfg.live).execute(&mut *tx).await?;
    if let Some(terms) = terms {
        let digest = sha(&terms);
        sqlx::query("INSERT INTO invitation_terms(invitation_id,pdf,sha256) VALUES(?,?,?)")
            .bind(&id)
            .bind(terms)
            .bind(digest)
            .execute(&mut *tx)
            .await?;
    }
    event(&mut tx, &id, "created", t).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({"id":id}))).into_response())
}
#[derive(Deserialize, Default)]
struct Input {
    phone: Option<String>,
    #[serde(default)]
    id: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    consent: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    terms_sha256: String,
    #[serde(default)]
    terms_accepted: bool,
}
fn prepare_email(cfg: &Config, mut payload: Value) -> Result<Value> {
    if !cfg.live {
        return Err(conflict("Envoi indisponible en simulation."));
    }
    if let Some(bcc) = &cfg.bcc_email {
        let duplicate = ["to", "cc", "bcc"]
            .iter()
            .filter_map(|field| payload.get(*field)?.as_array())
            .flatten()
            .filter_map(|recipient| recipient.get("email")?.as_str())
            .any(|email| email.trim().eq_ignore_ascii_case(bcc));
        if !duplicate {
            let recipient = json!({"email": bcc});
            if let Some(existing) = payload.get_mut("bcc").and_then(Value::as_array_mut) {
                existing.push(recipient);
            } else {
                payload["bcc"] = Value::Array(vec![recipient]);
            }
        }
    }
    Ok(payload)
}

async fn send_email(a: &App, payload: Value) -> Result<()> {
    brevo(a, "smtp/email", prepare_email(&a.cfg, payload)?).await
}

async fn brevo(a: &App, path: &str, payload: Value) -> Result<()> {
    let res = a
        .http
        .post(format!("https://api.brevo.com/v3/{path}"))
        .header("api-key", &a.cfg.brevo_key)
        .json(&payload)
        .send()
        .await;
    match res {
        Ok(r) if r.status().is_success() => Ok(()),
        _ => Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Envoi non confirmé. Vérifiez le prestataire avant toute nouvelle tentative.",
        )),
    }
}
async fn admin(
    State(a): State<App>,
    Path(action): Path<String>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> Result<Response> {
    a.cfg.admin(&h)?;
    if action == "list" {
        let rows = sqlx::query_as::<_, Invitation>(&format!(
            "{SELECT} WHERE simulation=? ORDER BY created DESC LIMIT 200"
        ))
        .bind(!a.cfg.live)
        .fetch_all(&a.db)
        .await?;
        return Ok(Json(json!({"simulation":!a.cfg.live,"items":rows.iter().map(|r|r.admin_json(&a.cfg)).collect::<Vec<_>>()})).into_response());
    }
    if !hex64(&input.id) {
        return Err(bad("Identifiant invalide."));
    }
    let mut tx = a.db.begin().await?;
    let row = load(&mut tx, &input.id, a.cfg.live).await?;
    let t = now();
    if matches!(action.as_str(), "original" | "signed" | "receipt" | "terms") {
        let res = download(None, &mut tx, &row, &action).await?;
        tx.commit().await?;
        return Ok(res);
    }
    row.pending(t)?;
    match action.as_str() {
        "revoke" => {
            sqlx::query("UPDATE invitations SET revoked=?,active_key=NULL,session_hash=NULL,otp_hash=NULL,test_code=NULL WHERE id=?").bind(t).bind(&row.id).execute(&mut *tx).await?;
            event(&mut tx, &row.id, "revoked", t).await?;
            tx.commit().await?;
        }
        "send" => {
            if !a.cfg.live || row.mail_state != "none" {
                return Err(conflict("Envoi indisponible ou déjà réservé."));
            }
            reserve(&mut tx, "live:email:global", t, 50).await?;
            reserve(
                &mut tx,
                &format!("live:email:{}", sha(row.email.to_lowercase())),
                t,
                5,
            )
            .await?;
            sqlx::query("UPDATE invitations SET mail_state='reserved' WHERE id=?")
                .bind(&row.id)
                .execute(&mut *tx)
                .await?;
            event(&mut tx, &row.id, "mail_reserved", t).await?;
            tx.commit().await?;
            let payload = invitation_payload(&a.cfg, &row);
            let send = send_email(&a, payload).await;
            let mut tx = a.db.begin().await?;
            sqlx::query("UPDATE invitations SET mail_state=?,mailed=? WHERE id=?")
                .bind(if send.is_ok() {
                    "accepted"
                } else {
                    "uncertain"
                })
                .bind(if send.is_ok() { Some(now()) } else { None })
                .bind(&row.id)
                .execute(&mut *tx)
                .await?;
            event(
                &mut tx,
                &row.id,
                if send.is_ok() {
                    "mail_accepted"
                } else {
                    "mail_uncertain"
                },
                now(),
            )
            .await?;
            tx.commit().await?;
            send?;
        }
        _ => return Err(ApiError(StatusCode::NOT_FOUND, "Route inconnue.")),
    }
    Ok(Json(json!({"ok":true})).into_response())
}
fn attachment(bytes: Vec<u8>, mime: &'static str, name: &str) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).unwrap(),
    );
    response
}
async fn terms_bytes(
    tx: &mut Transaction<'_, Sqlite>,
    row: &Invitation,
) -> Result<Option<Vec<u8>>> {
    if let Some(hash) = &row.terms_hash {
        let bytes: Vec<u8> =
            sqlx::query_scalar("SELECT pdf FROM invitation_terms WHERE invitation_id=?")
                .bind(&row.id)
                .fetch_one(&mut **tx)
                .await?;
        if !secure_eq(&sha(&bytes), hash) {
            return Err(conflict("CGV incohérentes."));
        }
        Ok(Some(bytes))
    } else {
        Ok(None)
    }
}

// A form POST lets the sandbox render inline email styles without changing the app CSP.
#[derive(Deserialize)]
struct Preview {
    id: String,
    token: String,
}
async fn preview(
    State(a): State<App>,
    mut headers: HeaderMap,
    axum::Form(form): axum::Form<Preview>,
) -> Result<Response> {
    headers.insert(
        "x-signdoc",
        HeaderValue::from_str(&form.token).map_err(|_| forbidden())?,
    );
    a.cfg.admin(&headers)?;
    let mut tx = a.db.begin().await?;
    let row = load(&mut tx, &form.id, a.cfg.live).await?;
    row.pending(now())?;
    let mut payload = invitation_payload(&a.cfg, &row);
    let Value::String(html) = payload["htmlContent"].take() else {
        return Err(unavailable());
    };
    Ok(axum::response::Html(html).into_response())
}

fn signer_receipt(cfg: &Config, raw: &str) -> Result<String> {
    let receipt: Value = serde_json::from_str(raw).map_err(|_| unavailable())?;
    let canonical = receipt["seal"]["canonicalJson"]
        .as_str()
        .ok_or_else(unavailable)?;
    if !secure_eq(
        &cfg.mac("receipt:v2", canonical),
        receipt["seal"]["value"].as_str().unwrap_or(""),
    ) {
        return Err(unavailable());
    }
    let mut evidence: Value = serde_json::from_str(canonical).map_err(|_| unavailable())?;
    if evidence != receipt["evidence"] {
        return Err(unavailable());
    }
    evidence["phone"] = json!(mask_phone(
        evidence["phone"].as_str().ok_or_else(unavailable)?
    ));
    Ok(seal_receipt(cfg, evidence)?.to_string())
}
fn seal_receipt(cfg: &Config, evidence: Value) -> Result<Value> {
    let canonical = serde_json::to_string(&evidence).map_err(|_| bad("Preuve invalide."))?;
    Ok(
        json!({"evidence":evidence,"seal":{"algorithm":"HMAC-SHA256","value":cfg.mac("receipt:v2",&canonical),"canonicalJson":canonical}}),
    )
}
async fn download(
    signer: Option<&Config>,
    tx: &mut Transaction<'_, Sqlite>,
    row: &Invitation,
    kind: &str,
) -> Result<Response> {
    if kind == "terms" {
        let bytes = terms_bytes(tx, row).await?.ok_or_else(unavailable)?;
        return Ok(attachment(bytes, "application/pdf", "CGV.pdf"));
    }
    if kind == "receipt" {
        return Ok(attachment(
            {
                let raw = row.receipt.as_deref().ok_or_else(unavailable)?;
                match signer {
                    Some(cfg) => signer_receipt(cfg, raw)?.into_bytes(),
                    None => raw.as_bytes().to_vec(),
                }
            },
            "application/json",
            "preuve-signdoc.json",
        ));
    }
    if kind == "signed" {
        let bytes: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT signed_pdf FROM invitations WHERE id=?")
                .bind(&row.id)
                .fetch_one(&mut **tx)
                .await?;
        return Ok(attachment(
            bytes.ok_or_else(unavailable)?,
            "application/pdf",
            "document-accord.pdf",
        ));
    }
    let bytes: Vec<u8> = sqlx::query_scalar("SELECT pdf FROM invitations WHERE id=?")
        .bind(&row.id)
        .fetch_one(&mut **tx)
        .await?;
    if !secure_eq(&sha(&bytes), &row.sha256) {
        return Err(conflict("Document incohérent."));
    }
    Ok(attachment(
        bytes,
        "application/pdf",
        "document-original.pdf",
    ))
}
async fn client(
    State(a): State<App>,
    Path(action): Path<String>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> Result<Response> {
    let id = a.cfg.client(&h)?;
    let mut tx = a.db.begin().await?;
    let row = load(&mut tx, &id, a.cfg.live).await?;
    let t = now();
    if action == "info" {
        row.may_verify(t)?;
        // Before verification, expose no PDF, reference, recipient or consent.
        let verified = row.session(&h, t).is_ok();
        return Ok(Json(if verified {
            row.info()
        } else {
            row.otp_state(&mut tx, t).await?
        })
        .into_response());
    }
    if matches!(action.as_str(), "original" | "signed" | "receipt" | "terms") {
        row.session(&h, t)?;
        let res = download(Some(&a.cfg), &mut tx, &row, &action).await?;
        tx.commit().await?;
        return Ok(res);
    }
    match action.as_str() {
        "otp" => {
            row.may_verify(t)?;

            if row.sends >= OTP_MAX || t < row.resend_at() {
                return Err(throttled());
            }
            let recipient = if row.phone.is_empty() {
                let phone = input
                    .phone
                    .as_deref()
                    .and_then(normalize_phone)
                    .ok_or_else(|| bad("Mobile invalide. Utilisez le format +33… ou 06 / 07."))?;
                sqlx::query("INSERT INTO pending_phones(invitation_id,phone) VALUES(?,?) ON CONFLICT(invitation_id) DO UPDATE SET phone=excluded.phone").bind(&id).bind(&phone).execute(&mut *tx).await?;
                phone
            } else {
                if input.phone.is_some() {
                    return Err(bad("Numéro déjà enregistré. Contactez Trevia Lab."));
                }
                row.phone.clone()
            };
            for (scope, max) in row.sms_scopes(&recipient) {
                reserve(&mut tx, &scope, t, max).await?;
            }
            let code = format!("{:06}", OsRng.gen_range(0..1_000_000u32));
            let nonce = random_token();
            let hash = a.cfg.mac("otp:v2", format!("{id}:{nonce}:{code}"));
            sqlx::query("UPDATE invitations SET otp_hash=?,otp_nonce=?,test_code=?,requested=?,otp_expires=?,sends=sends+1,session_hash=NULL,session_expires=NULL,verified=NULL WHERE id=?")
            .bind(hash).bind(nonce).bind(if row.simulation{Some(code.clone())}else{None}).bind(t).bind(t+OTP_LIFETIME).bind(&id).execute(&mut *tx).await?;
            event(
                &mut tx,
                &id,
                if row.signed_at.is_some() {
                    "copy_otp_reserved"
                } else {
                    "otp_reserved"
                },
                t,
            )
            .await?;
            tx.commit().await?;
            let sent = if a.cfg.live {
                brevo(&a,"transactionalSMS/send",json!({"sender":a.cfg.sms_sender,"recipient":recipient.trim_start_matches('+'),"content":sms_content(&a.cfg.origin,&code)?,"type":"transactional"})).await
            } else {
                Ok(())
            };
            let mut tx = a.db.begin().await?;
            event(
                &mut tx,
                &id,
                if sent.is_ok() {
                    "otp_accepted"
                } else {
                    "otp_uncertain"
                },
                now(),
            )
            .await?;
            tx.commit().await?;
            sent?;
            Ok(Json(json!({"ok":true,"simulation":row.simulation})).into_response())
        }
        "verify" => {
            row.may_verify(t)?;
            if row.otp_expires.is_some_and(|until| until <= t) {
                return Err(bad("Votre code a expiré. Demandez un nouveau code."));
            }
            if row.otp_hash.is_none() {
                return Err(bad("Demandez un nouveau code."));
            }
            let code = input.code.trim();
            let expected = a.cfg.mac(
                "otp:v2",
                format!("{id}:{}:{code}", row.otp_nonce.as_deref().unwrap_or("")),
            );
            if code.len() != 6
                || !code.bytes().all(|x| x.is_ascii_digit())
                || !secure_eq(&expected, row.otp_hash.as_deref().unwrap_or(""))
            {
                sqlx::query("UPDATE invitations SET attempts=attempts+1 WHERE id=?")
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                event(&mut tx, &id, "otp_failed", t).await?;
                tx.commit().await?;
                return Err(bad("Le code saisi est incorrect."));
            }
            let session = random_token();
            if row.phone.is_empty() {
                let phone: String = sqlx::query_scalar(
                    "DELETE FROM pending_phones WHERE invitation_id=? RETURNING phone",
                )
                .bind(&id)
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query("UPDATE invitations SET phone=? WHERE id=? AND phone=''")
                    .bind(phone)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                event(&mut tx, &id, "signer_phone_verified", t).await?;
            }
            sqlx::query("UPDATE invitations SET otp_hash=NULL,otp_nonce=NULL,test_code=NULL,otp_expires=NULL,session_hash=?,session_expires=?,verified=? WHERE id=?")
                .bind(sha(&session)).bind(t+30*MINUTE).bind(t).bind(&id).execute(&mut *tx).await?;
            event(
                &mut tx,
                &id,
                if row.signed_at.is_some() {
                    "copy_otp_verified"
                } else {
                    "otp_verified"
                },
                t,
            )
            .await?;
            tx.commit().await?;
            Ok(Json(json!({"session":session,"info":row.info()})).into_response())
        }
        "sign" => {
            row.pending(t)?;
            row.session(&h, t)?;
            let name = input.name.trim();
            if !clean(name, 120)
                || name.chars().count() < 3
                || name.chars().any(char::is_control)
                || input.consent != row.consent
                || !secure_eq(&input.sha256, &row.sha256)
            {
                return Err(bad("Vérifiez le nom, le document et votre accord."));
            }
            let terms = terms_bytes(&mut tx, &row).await?;
            if row.kind == "DEVIS" {
                let hash = row.terms_hash.as_deref().ok_or_else(|| {
                    conflict("Ancien devis sans CGV : demandez une nouvelle invitation.")
                })?;
                if !input.terms_accepted || !secure_eq(&input.terms_sha256, hash) {
                    return Err(bad("Vous devez accepter les CGV correspondant à ce devis."));
                }
            }
            let terms_hash = row.terms_hash.clone();
            let pdf: Vec<u8> = sqlx::query_scalar("SELECT pdf FROM invitations WHERE id=?")
                .bind(&id)
                .fetch_one(&mut *tx)
                .await?;
            if sha(&pdf) != row.sha256 {
                return Err(conflict("Document incohérent."));
            }
            let name = name.to_owned();
            let otp_verified = row.verified.unwrap_or(0);
            let digest = row.sha256.clone();
            let reference = row.r#ref.clone();
            let kind = row.kind.clone();
            let consent = row.consent.clone();
            let simulation = row.simulation;
            let email = row.email.clone();
            let phone = row.phone.clone();
            let created = row.created;
            let n = name.clone();
            let signed = tokio::task::spawn_blocking(move || signed_copy(&pdf, &row, &n, t))
                .await
                .map_err(|_| bad("Échec du relevé PDF."))?
                .map_err(|_| bad("Ce PDF ne peut pas être annoté."))?;
            event(&mut tx, &id, "signed", t).await?;
            let events = sqlx::query_as::<_, (i64, String)>(
                "SELECT at,action FROM events WHERE invitation_id=? ORDER BY seq",
            )
            .bind(&id)
            .fetch_all(&mut *tx)
            .await?;
            let evidence = json!({"version":2,"termsSha256":terms_hash,"termsAccepted":kind=="DEVIS","id":id,"type":kind,"ref":reference,"name":name,"email":email,"phone":phone,"phoneSource":if events.iter().any(|(_,action)|action=="signer_phone_verified"){"signataire"}else{"atelier"},"phoneVerified":true,"consent":consent,"originalSha256":digest,"annotatedSha256":sha(&signed),"createdAt":timestamp(created),"verifiedAt":timestamp(otp_verified),"signedAt":timestamp(t),"channel":if simulation{"simulation"}else{"SMS"},"simulation":simulation,"atelierConfigured":a.cfg.admin_name,"events":events.iter().map(|(at,action)|json!({"at":timestamp(*at),"action":action})).collect::<Vec<_>>()});
            let receipt = seal_receipt(&a.cfg, evidence)?;
            sqlx::query("UPDATE invitations SET signed_at=?,receipt=?,signed_pdf=?,active_key=NULL,otp_hash=NULL,test_code=NULL,session_expires=?,attempts=0,sends=0,requested=NULL WHERE id=?")
               .bind(t).bind(receipt.to_string()).bind(&signed).bind(t+30*MINUTE).bind(&id).execute(&mut *tx).await?;
            // Signature is durable even if the notification fails.
            let initial = if simulation { "simulation" } else { "reserved" };
            sqlx::query("INSERT INTO confirmations(invitation_id,state,updated) VALUES(?,?,?)")
                .bind(&id)
                .bind(initial)
                .bind(t)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            let state = if simulation {
                "simulation"
            } else {
                let payload = confirmation_payload(
                    &a.cfg,
                    &email,
                    &kind,
                    &reference,
                    &signed,
                    terms.as_deref(),
                );
                let state = if send_email(&a, payload).await.is_ok() {
                    "accepted"
                } else {
                    "uncertain"
                };
                // On an interrupted request, the durable reserved state remains visible to the atelier.
                if sqlx::query("UPDATE confirmations SET state=?,updated=? WHERE invitation_id=?")
                    .bind(state)
                    .bind(now())
                    .bind(&id)
                    .execute(&a.db)
                    .await
                    .is_err()
                {
                    "reserved"
                } else {
                    state
                }
            };
            Ok(
                Json(json!({"ok":true,"signedAt":timestamp(t),"confirmationState":state}))
                    .into_response(),
            )
        }
        _ => Err(ApiError(StatusCode::NOT_FOUND, "Route inconnue.")),
    }
}
async fn secure_headers(req: axum::extract::Request, next: Next) -> Response {
    let preview = req.uri().path() == "/api/admin/preview";
    let atelier = matches!(req.uri().path(), "/atelier" | "/atelier.html");
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    for (name,value) in [("cache-control","no-store"),("x-content-type-options","nosniff"),("x-frame-options","DENY"),("referrer-policy","no-referrer"),("x-robots-tag","noindex, nofollow"),("permissions-policy","camera=(), microphone=(), geolocation=()"),("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self'; connect-src 'self'; frame-src blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'")]{
        h.insert(axum::http::HeaderName::from_static(name),HeaderValue::from_static(value));
    }
    if preview {
        h.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
        h.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; base-uri 'none'; frame-ancestors 'self'; form-action 'none'; sandbox"));
    } else if atelier {
        h.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        );
        let csp = h[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .replace("frame-src blob:", "frame-src 'self'");
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_str(&csp).unwrap(),
        );
    }
    r
}
fn asset(data: &'static [u8], mime: &'static str) -> Response {
    ([(header::CONTENT_TYPE, mime)], Body::from(data)).into_response()
}
fn router(a: App) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async {
                asset(
                    include_bytes!("../public/index.html"),
                    "text/html; charset=utf-8",
                )
            }),
        )
        .route(
            "/atelier",
            get(|| async {
                asset(
                    include_bytes!("../public/atelier.html"),
                    "text/html; charset=utf-8",
                )
            }),
        )
        .route(
            "/atelier.html",
            get(|| async {
                asset(
                    include_bytes!("../public/atelier.html"),
                    "text/html; charset=utf-8",
                )
            }),
        )
        .route(
            "/app.css",
            get(|| async {
                asset(
                    include_bytes!("../public/app.css"),
                    "text/css; charset=utf-8",
                )
            }),
        )
        .route(
            "/client.js",
            get(|| async {
                asset(
                    include_bytes!("../public/client.js"),
                    "text/javascript; charset=utf-8",
                )
            }),
        )
        .route(
            "/atelier.js",
            get(|| async {
                asset(
                    include_bytes!("../public/atelier.js"),
                    "text/javascript; charset=utf-8",
                )
            }),
        )
        .route(
            "/inter.woff2",
            get(|| async { asset(include_bytes!("../public/inter.woff2"), "font/woff2") }),
        )
        .route(
            "/geist.woff2",
            get(|| async { asset(include_bytes!("../public/geist.woff2"), "font/woff2") }),
        )
        .route(
            "/trevia.webp",
            get(|| async { asset(include_bytes!("../public/trevia.webp"), "image/webp") }),
        )
        .route(
            "/healthz",
            get(|State(a): State<App>| async move {
                if sqlx::query("SELECT 1").execute(&a.db).await.is_ok() {
                    StatusCode::OK
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        )
        .route(
            "/signature-logo.png",
            get(|| async { asset(include_bytes!("email/logo.png"), "image/png") }),
        )
        .route(
            "/api/admin/preview",
            post(preview).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/api/admin/create",
            post(create).layer(DefaultBodyLimit::max(MAX_PDF + MAX_TERMS + 64 * 1024)),
        )
        .route(
            "/api/admin/{action}",
            post(admin).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/client/{action}",
            post(client).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .layer(middleware::from_fn(secure_headers))
        .with_state(a)
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().collect();
    if args.get(1).is_some_and(|s| s == "init-secrets") {
        let token = random_token();
        println!(
            "ADMIN_TOKEN={token}\nSIGNDOC_ADMIN_HASH={}\nSIGNDOC_KEY={}",
            sha(&token),
            random_token()
        );
        return Ok(());
    }
    if args.get(1).is_some_and(|s| s == "verify-receipt") {
        if args.len() != 5 && args.len() != 6 {
            return Err(anyhow!(
                "verify-receipt <preuve.json> <original.pdf> <accord.pdf> [CGV.pdf]"
            ));
        }
        let key = env::var("SIGNDOC_KEY").context("SIGNDOC_KEY manquant")?;
        if !hex64(&key) {
            return Err(anyhow!("Clé invalide"));
        }
        let receipt: Value = serde_json::from_slice(&std::fs::read(&args[2])?)?;
        let canonical = receipt["seal"]["canonicalJson"]
            .as_str()
            .context("JSON canonique absent")?;
        let evidence: Value = serde_json::from_str(canonical)?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&hex::decode(key)?)?;
        mac.update(b"receipt:v2\0");
        mac.update(canonical.as_bytes());
        let seal = hex::encode(mac.finalize().into_bytes());
        if evidence != receipt["evidence"]
            || receipt["seal"]["algorithm"] != "HMAC-SHA256"
            || !secure_eq(&seal, receipt["seal"]["value"].as_str().unwrap_or(""))
            || evidence["originalSha256"] != sha(std::fs::read(&args[3])?)
            || evidence["annotatedSha256"] != sha(std::fs::read(&args[4])?)
        {
            return Err(anyhow!("Preuve ou document incohérent"));
        }
        if let Some(hash) = evidence["termsSha256"].as_str() {
            if args.len() != 6 || !secure_eq(hash, &sha(std::fs::read(&args[5])?)) {
                return Err(anyhow!("CGV originales requises ou incohérentes"));
            }
        }
        println!("Sceau HMAC et empreintes des PDF vérifiés (preuve interne uniquement).");
        return Ok(());
    }
    let file = env::var("SIGNDOC_DB").unwrap_or("data/signdoc.sqlite".into());
    if let Some(parent) = std::path::Path::new(&file).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let db = open_db(&file).await?;
    if args.get(1).is_some_and(|s| s == "backup") {
        let target = args.get(2).context("backup <nouveau fichier>")?;
        if std::path::Path::new(target).exists() {
            return Err(anyhow!("Le fichier cible existe."));
        }
        sqlx::query("VACUUM INTO ?")
            .bind(target)
            .execute(&db)
            .await?;
        println!("Sauvegarde SQLite créée.");
        return Ok(());
    }
    let cfg = Arc::new(Config::from_env()?);
    let a = App {
        db,
        cfg,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
    };
    let bind = env::var("SIGNDOC_BIND").unwrap_or("0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!(
        "Trevia SignDoc V2.1 — mode {} — {bind}",
        if a.cfg.live { "live" } else { "simulation" }
    );
    axum::serve(listener, router(a))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    const ADMIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn sample_pdf() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let font =
            doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Td", vec![40.into(), 780.into()]),
                Operation::new("Tj", vec![Object::string_literal("Document fictif")]),
                Operation::new("ET", vec![]),
            ],
        };
        let stream = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()],"Contents"=>stream,"Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}});
        doc.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
        );
        let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        doc.trailer.set("Root", root);
        let mut b = Vec::new();
        doc.save_to(&mut b).unwrap();
        b
    }
    struct Fixture {
        app: Router,
        db: SqlitePool,
        path: std::path::PathBuf,
        cfg: Arc<Config>,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
    async fn fixture() -> Fixture {
        let path = std::env::temp_dir().join(format!("signdoc-test-{}", random_token()));
        std::fs::create_dir(&path).unwrap();
        let db = open_db(path.join("test.sqlite").to_str().unwrap())
            .await
            .unwrap();
        let cfg = Arc::new(Config {
            origin: "https://test.example".into(),
            key: vec![7; 32],
            admin_hash: sha(ADMIN),
            admin_name: "Test".into(),
            live: false,
            brevo_key: "".into(),
            sender_email: "contact@example.test".into(),
            bcc_email: Some("archive@example.test".into()),
            sms_sender: "TreviaLab".into(),
        });
        let app = router(App {
            db: db.clone(),
            cfg: cfg.clone(),
            http: reqwest::Client::new(),
        });
        Fixture { app, db, path, cfg }
    }
    async fn call(
        app: &Router,
        route: &str,
        token: &str,
        session: &str,
        origin: &str,
        data: Value,
    ) -> (StatusCode, Vec<u8>) {
        let req = Request::builder()
            .method("POST")
            .uri(route)
            .header("content-type", "application/json")
            .header("origin", origin)
            .header("x-signdoc", token)
            .header("x-verification", session)
            .body(Body::from(data.to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        assert_eq!(res.headers()["cache-control"], "no-store");
        (
            status,
            res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        )
    }
    async fn api(
        f: &Fixture,
        route: &str,
        token: &str,
        session: &str,
        data: Value,
    ) -> (StatusCode, Value) {
        let (status, b) = call(&f.app, route, token, session, &f.cfg.origin, data).await;
        (status, serde_json::from_slice(&b).unwrap_or(json!(null)))
    }
    async fn create_test(
        f: &Fixture,
        reference: &str,
        replacement: Option<&str>,
    ) -> (StatusCode, Value) {
        create_kind(f, reference, replacement, "BAT", false).await
    }
    async fn create_kind(
        f: &Fixture,
        reference: &str,
        replacement: Option<&str>,
        kind: &str,
        with_terms: bool,
    ) -> (StatusCode, Value) {
        let boundary = "TestBoundary123";
        let mut body = Vec::new();
        let mut fields = vec![
            ("type", kind),
            ("ref", reference),
            ("email", "client@example.test"),
            ("phone", "0612345678"),
            ("message", "Document fictif"),
        ];
        if let Some(r) = replacement {
            fields.push(("replace", r));
        }
        for (name, value) in fields {
            body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
        }
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"pdf\"; filename=\"test.pdf\"\r\nContent-Type: application/pdf\r\n\r\n").bytes());
        body.extend(sample_pdf());
        if with_terms {
            body.extend(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"terms\"; filename=\"CGV.pdf\"\r\nContent-Type: application/pdf\r\n\r\n").bytes());
            body.extend(sample_pdf());
        }
        body.extend(format!("\r\n--{boundary}--\r\n").bytes());
        let req = Request::builder()
            .method("POST")
            .uri("/api/admin/create")
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header("origin", &f.cfg.origin)
            .header("x-signdoc", ADMIN)
            .body(Body::from(body))
            .unwrap();
        let res = f.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let b = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&b).unwrap())
    }
    fn invite(f: &Fixture, id: &str) -> String {
        f.cfg.link(id).split_once('#').unwrap().1.to_string()
    }
    async fn otp_session(f: &Fixture, token: &str, id: &str) -> String {
        assert_eq!(
            api(f, "/api/client/otp", token, "", json!({})).await.0,
            StatusCode::OK
        );
        let code: String = sqlx::query_scalar("SELECT test_code FROM invitations WHERE id=?")
            .bind(id)
            .fetch_one(&f.db)
            .await
            .unwrap();
        let (s, v) = api(f, "/api/client/verify", token, "", json!({"code":code})).await;
        assert_eq!(s, StatusCode::OK);
        v["session"].as_str().unwrap().into()
    }
    #[test]
    fn optional_bcc_validation() {
        for value in [None, Some(""), Some("   ")] {
            assert_eq!(parse_bcc(value).unwrap(), None);
        }
        assert_eq!(
            parse_bcc(Some("  archive+docs@example.test "))
                .unwrap()
                .as_deref(),
            Some("archive+docs@example.test")
        );
        for value in [
            "invalid",
            "a@localhost",
            "a@example.test,b@example.test",
            "Name <a@example.test>",
            "a@example.test\r\nCc: b@example.test",
        ] {
            assert_eq!(
                parse_bcc(Some(value)).unwrap_err().to_string(),
                "SIGNDOC_BCC_EMAIL invalide"
            );
        }
    }

    #[tokio::test]
    async fn email_recipients_and_simulation() {
        let f = fixture().await;
        let payload = json!({"to":[{"email":"client@example.test"}],"subject":"Test","textContent":"Message"});
        assert!(prepare_email(&f.cfg, payload.clone()).is_err());
        let mut cfg = (*f.cfg).clone();
        cfg.live = true;
        for field in ["to", "cc", "bcc"] {
            let mut existing = payload.clone();
            existing[field] =
                json!([{"email":"other@example.test"},{"email":"ARCHIVE@example.test"}]);
            assert_eq!(prepare_email(&cfg, existing.clone()).unwrap(), existing);
        }
        cfg.bcc_email = None;
        assert_eq!(prepare_email(&cfg, payload.clone()).unwrap(), payload);
    }

    #[tokio::test]
    async fn native_bcc_preserves_invitations_and_attachments() {
        let f = fixture().await;
        let mut cfg = (*f.cfg).clone();
        cfg.live = true; // Construction JSON uniquement, aucun appel réseau.
        for kind in ["BAT", "DEVIS"] {
            let (status, data) = create_kind(&f, kind, None, kind, kind == "DEVIS").await;
            assert_eq!(status, StatusCode::CREATED);
            let id = data["id"].as_str().unwrap();
            let (_, list) = api(&f, "/api/admin/list", ADMIN, "", json!({})).await;
            assert!(!list.to_string().contains("archive@example.test"));
            let (status, _) = api(&f, "/api/admin/send", ADMIN, "", json!({"id":id})).await;
            assert_eq!(status, StatusCode::CONFLICT);
            let mut tx = f.db.begin().await.unwrap();
            let row = load(&mut tx, id, false).await.unwrap();
            tx.commit().await.unwrap();
            let invitation = invitation_payload(&cfg, &row);
            assert_eq!(
                invitation["subject"],
                format!("Trevia Lab · {kind} {kind} à signer")
            );
            let text = invitation["textContent"].as_str().unwrap();
            assert!(text.contains(&row.message) && text.contains(&cfg.link(id)));
            assert!(text.contains(include_str!("email/signature.txt").trim()));
            assert!(invitation["htmlContent"]
                .as_str()
                .unwrap()
                .contains(&cfg.link(id)));
            let terms = (kind == "DEVIS").then_some(&b"terms"[..]);
            let confirmation = confirmation_payload(&cfg, &row.email, kind, kind, b"signed", terms);
            assert!(!confirmation["htmlContent"]
                .as_str()
                .unwrap()
                .contains("Accéder au document"));
            for original in [invitation, confirmation] {
                let html = original["htmlContent"].as_str().unwrap();
                assert!(html.contains("https://test.example/signature-logo.png"));
                assert_eq!(html.matches("Objets personnalisés").count(), 1);
                assert!(original["textContent"]
                    .as_str()
                    .unwrap()
                    .contains(include_str!("email/signature.txt").trim()));
                assert!(html.contains(if kind == "DEVIS" {
                    "devis"
                } else {
                    "bon à tirer"
                }));
                assert_eq!(original["to"], json!([{"email":"client@example.test"}]));
                let mut prepared = prepare_email(&cfg, original.clone()).unwrap();
                assert_eq!(
                    prepared.as_object_mut().unwrap().remove("bcc"),
                    Some(json!([{"email":"archive@example.test"}]))
                );
                assert_eq!(prepared, original);
            }
        }
    }

    #[tokio::test]
    async fn quote_terms_and_confirmation() {
        let f = fixture().await;
        assert_eq!(
            create_kind(&f, "DEV-001", None, "DEVIS", false).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            create_kind(&f, "BAT-TERMS", None, "BAT", true).await.0,
            StatusCode::BAD_REQUEST
        );
        let (status, v) = create_kind(&f, "DEV-001", None, "DEVIS", true).await;
        assert_eq!(status, StatusCode::CREATED);
        let id = v["id"].as_str().unwrap();
        let token = invite(&f, id);
        assert_eq!(
            api(&f, "/api/client/terms", &token, "", json!({})).await.0,
            StatusCode::FORBIDDEN
        );
        let session = otp_session(&f, &token, id).await;
        let (_, info) = api(&f, "/api/client/info", &token, &session, json!({})).await;
        let (status, cgv) = call(
            &f.app,
            "/api/client/terms",
            &token,
            &session,
            &f.cfg.origin,
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let hash = sha(&cgv);
        assert_eq!(info["termsSha256"], hash);
        let mut sign =
            json!({"name":"Client Test","sha256":info["sha256"],"consent":info["consent"]});
        assert_eq!(
            api(&f, "/api/client/sign", &token, &session, sign.clone())
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        sign["terms_accepted"] = json!(true);
        sign["terms_sha256"] = json!("incorrect");
        assert_eq!(
            api(&f, "/api/client/sign", &token, &session, sign.clone())
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        sign["terms_sha256"] = json!(hash);
        let (status, result) = api(&f, "/api/client/sign", &token, &session, sign).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["confirmationState"], "simulation");
        let (_, receipt) = api(&f, "/api/client/receipt", &token, &session, json!({})).await;
        assert_eq!(receipt["evidence"]["termsSha256"], hash);
        assert_eq!(receipt["evidence"]["termsAccepted"], true);
        let (_, list) = api(&f, "/api/admin/list", ADMIN, "", json!({})).await;
        assert_eq!(list["items"][0]["confirmationState"], "simulation");
        let (_, signed) = call(
            &f.app,
            "/api/client/signed",
            &token,
            &session,
            &f.cfg.origin,
            json!({}),
        )
        .await;
        let payload = confirmation_payload(
            &f.cfg,
            "client@example.test",
            "DEVIS",
            "DEV-001",
            &signed,
            Some(&cgv),
        );
        assert_eq!(payload["to"][0]["email"], "client@example.test");
        assert_eq!(
            STANDARD
                .decode(payload["attachment"][0]["content"].as_str().unwrap())
                .unwrap(),
            signed
        );
        assert_eq!(
            STANDARD
                .decode(payload["attachment"][1]["content"].as_str().unwrap())
                .unwrap(),
            cgv
        );
        let payload =
            confirmation_payload(&f.cfg, "client@example.test", "BAT", "001", &signed, None);
        assert_eq!(payload["attachment"].as_array().unwrap().len(), 1);
    }
    #[tokio::test]
    async fn complete_flow_and_receipt() {
        let f = fixture().await;
        let (status, j) = create_test(&f, "BAT-001", None).await;
        assert_eq!(status, StatusCode::CREATED);
        let id = j["id"].as_str().unwrap();
        let token = invite(&f, id);
        let (_, info) = api(&f, "/api/client/info", &token, "", json!({})).await;
        assert!(info.get("ref").is_none());
        assert_eq!(
            api(&f, "/api/client/original", &token, "", json!({}))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        let session = otp_session(&f, &token, id).await;
        assert_eq!(
            api(
                &f,
                "/api/client/verify",
                &token,
                "",
                json!({"code":"123456"})
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        let (s, original) = call(
            &f.app,
            "/api/client/original",
            &token,
            &session,
            &f.cfg.origin,
            json!({}),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(Document::load_mem(&original).unwrap().get_pages().len(), 1);
        let (_, info) = api(&f, "/api/client/info", &token, &session, json!({})).await;
        let sign = json!({"name":"Élodie Test","sha256":sha(&original),"consent":info["consent"]});
        assert_eq!(
            api(
                &f,
                "/api/client/sign",
                &token,
                &session,
                json!({"name":"Nom Test","sha256":"incorrect","consent":info["consent"]})
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            api(&f, "/api/client/sign", &token, &session, sign.clone())
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            api(&f, "/api/client/sign", &token, &session, sign).await.0,
            StatusCode::GONE
        );
        let (s, pdf) = call(
            &f.app,
            "/api/client/signed",
            &token,
            &session,
            &f.cfg.origin,
            json!({}),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(Document::load_mem(&pdf).unwrap().get_pages().len(), 2);
        let (s, receipt) = api(&f, "/api/client/receipt", &token, &session, json!({})).await;
        assert_eq!(s, StatusCode::OK);
        let canonical = receipt["seal"]["canonicalJson"].as_str().unwrap();
        assert_eq!(f.cfg.mac("receipt:v2", canonical), receipt["seal"]["value"]);
        assert_eq!(receipt["evidence"]["originalSha256"], sha(&original));
        assert_eq!(receipt["evidence"]["annotatedSha256"], sha(&pdf));
        assert_eq!(receipt["evidence"]["name"], "Élodie Test");
        let reauth = otp_session(&f, &token, id).await;
        assert_eq!(
            api(&f, "/api/client/receipt", &token, &reauth, json!({}))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            api(&f, "/api/client/receipt", &token, &session, json!({}))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    #[tokio::test]
    async fn admin_auth_origin_and_no_exposed_files() {
        let f = fixture().await;
        assert_eq!(
            api(&f, "/api/admin/list", "bad", "", json!({})).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(
                &f.app,
                "/api/admin/list",
                ADMIN,
                "",
                "https://evil.example",
                json!({})
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            api(&f, "/api/admin/list", ADMIN, "", json!({})).await.0,
            StatusCode::OK
        );
        for uri in [
            "/.env",
            "/Cargo.toml",
            "/src/schema.sql",
            "/data/signdoc.sqlite",
            "/api.php",
        ] {
            let res = f
                .app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }
    }
    #[tokio::test]
    async fn replace_revoke_and_expire() {
        let f = fixture().await;
        let (_, j) = create_test(&f, "BAT-2", None).await;
        let old = j["id"].as_str().unwrap();
        let (s, j2) = create_test(&f, "BAT-2", None).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(j2["id"], old);
        let (s, replaced) = create_test(&f, "BAT-2", Some(old)).await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(
            api(&f, "/api/client/info", &invite(&f, old), "", json!({}))
                .await
                .0,
            StatusCode::GONE
        );
        let id = replaced["id"].as_str().unwrap();
        let token = invite(&f, id);
        assert_eq!(
            api(&f, "/api/admin/revoke", ADMIN, "", json!({"id":id}))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::GONE
        );
        let (_, j) = create_test(&f, "BAT-3", None).await;
        let id = j["id"].as_str().unwrap();
        sqlx::query("UPDATE invitations SET expires=0 WHERE id=?")
            .bind(id)
            .execute(&f.db)
            .await
            .unwrap();
        assert_eq!(
            api(&f, "/api/client/info", &invite(&f, id), "", json!({}))
                .await
                .0,
            StatusCode::GONE
        );
    }
    #[tokio::test]
    async fn otp_deadlines_survive_reload_and_respect_quotas() {
        let f = fixture().await;
        let (_, j) = create_test(&f, "BAT-OTP", None).await;
        let id = j["id"].as_str().unwrap();
        let token = invite(&f, id);
        let info = || api(&f, "/api/client/info", &token, "", json!({}));
        let (_, initial) = info().await;
        assert_eq!(initial["retryMs"], 0);
        assert!(initial["validMs"].is_null());
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::OK
        );
        let (_, after) = info().await;
        assert!((1..=MINUTE).contains(&after["retryMs"].as_i64().unwrap()));
        assert_eq!(
            after["validMs"].as_i64().unwrap() - after["retryMs"].as_i64().unwrap(),
            4 * MINUTE
        );
        for private in [
            "phone", "email", "id", "ref", "testCode", "otp_hash", "message",
        ] {
            assert!(after.get(private).is_none());
        }
        sqlx::query("UPDATE invitations SET requested=requested-60001 WHERE id=?")
            .bind(id)
            .execute(&f.db)
            .await
            .unwrap();
        assert_eq!(info().await.1["retryMs"], 0);
        sqlx::query("UPDATE dispatch_limits SET count=50")
            .execute(&f.db)
            .await
            .unwrap();
        assert_ne!(info().await.1["retryMs"], 0);
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
        sqlx::query("UPDATE invitations SET sends=4,otp_expires=1 WHERE id=?")
            .bind(id)
            .execute(&f.db)
            .await
            .unwrap();
        let (_, end) = info().await;
        assert!(end["retryMs"].is_null());
        assert_eq!(end["validMs"], 0);
        let (status, result) = api(
            &f,
            "/api/client/verify",
            &token,
            "",
            json!({"code":"123456"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(result["error"].as_str().unwrap().contains("expiré"));
    }

    #[tokio::test]
    async fn email_template_escapes_customer_content() {
        let f = fixture().await;
        let (_, j) = create_test(&f, "BAT-HTML", None).await;
        let mut tx = f.db.begin().await.unwrap();
        let mut row = load(&mut tx, j["id"].as_str().unwrap(), false)
            .await
            .unwrap();
        row.message = "Bonjour A & B\r\n<script>alert(1)</script> \"merci\"".into();
        row.r#ref = "<img onerror=alert(1)>".into();
        let mail = invitation_payload(&f.cfg, &row);
        let html = mail["htmlContent"].as_str().unwrap();
        assert!(html.contains("A &amp; B<br>&lt;script&gt;"));
        assert!(html.contains("&quot;merci&quot;"));
        assert!(html.contains("&lt;img onerror="));
        assert!(!html.contains("<script>") && !html.contains("<img onerror"));
        assert!(mail["textContent"].as_str().unwrap().contains(&row.message));
        assert!(!html.contains("archive@example.test"));
    }

    #[tokio::test]
    async fn rate_limits_and_attempts() {
        let f = fixture().await;
        let (_, j) = create_test(&f, "BAT-4", None).await;
        let id = j["id"].as_str().unwrap();
        let token = invite(&f, id);
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::OK
        );
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
        for _ in 0..5 {
            assert_eq!(
                api(&f, "/api/client/verify", &token, "", json!({"code":"BAD"}))
                    .await
                    .0,
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(
            api(&f, "/api/client/otp", &token, "", json!({})).await.0,
            StatusCode::GONE
        );
        assert_eq!(
            api(&f, "/api/client/info", &format!("{token}0"), "", json!({}))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    #[tokio::test]
    async fn backup_has_same_data() {
        let f = fixture().await;
        let (s, _) = create_test(&f, "BACKUP", None).await;
        assert_eq!(s, StatusCode::CREATED);
        let dest = f.path.join("backup.sqlite");
        sqlx::query("VACUUM INTO ?")
            .bind(dest.to_str().unwrap())
            .execute(&f.db)
            .await
            .unwrap();
        let backup = open_db(dest.to_str().unwrap()).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM invitations")
            .fetch_one(&backup)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }
    #[test]
    fn input_validation() {
        assert_eq!(
            normalize_phone("06 12 34 56 78").as_deref(),
            Some("+33612345678")
        );
        assert!(normalize_phone("+0000000000").is_none());
        let sms = sms_content("https://sign.trevialab.fr", "012345").unwrap();
        assert!(sms.ends_with("\n@sign.trevialab.fr #012345") && sms.len() <= 160);
        assert!(validate_pdf(b"%PDF- fake").is_err());
        assert!(validate_pdf(&sample_pdf()).is_ok());
    }
}
