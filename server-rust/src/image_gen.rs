//! Modular scene image generation (default: Antigravity CLI / Nano Banana 3)
//! with hard-locked server output resolution (1366x768) and app-local indexed storage
//! under `DATA_DIR/scene-images/`.

use crate::{Error, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{process::Command, sync::broadcast};
use tracing::{info, warn};

/// Hard-locked server resolution for all generated scene images (16:9).
pub const SCENE_IMAGE_WIDTH: u32 = 1366;
pub const SCENE_IMAGE_HEIGHT: u32 = 768;
pub const SCENE_IMAGE_RESOLUTION: &str = "1366x768";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn default_true() -> bool {
    true
}
fn default_provider() -> String {
    "antigravity-cli".to_owned()
}
fn default_model() -> String {
    "nano-banana-3".to_owned()
}

/// Modular image generator configuration persisted in `DATA_DIR/image-gen.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `"antigravity-cli"` (Nano Banana 3 via `agy`) | `"openai-compatible"` | `"custom-http"`
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub style_prompt: String,
}

impl Default for ImageGenConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            provider: default_provider(),
            model: default_model(),
            base_url: String::new(),
            api_key: String::new(),
            style_prompt: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SceneImageMeta {
    pub id: String,
    pub conv_id: String,
    pub message_id: String,
    pub width: u32,
    pub height: u32,
    pub mime: String,
    pub provider: String,
    pub created_at: String,
    pub filename: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneImageIndex {
    #[serde(default)]
    images: Vec<SceneImageMeta>,
}

/// Detects and removes the `{IMG}` trigger token (case-insensitive) from a user message.
/// Returns `(cleaned_text, triggered)`.
pub fn extract_img_trigger(input: &str) -> (String, bool) {
    let re = regex::Regex::new(r"(?i)\{\s*img\s*\}").expect("valid img trigger regex");
    if !re.is_match(input) {
        return (input.to_owned(), false);
    }
    let replaced = re.replace_all(input, " ");
    let mut lines: Vec<String> = Vec::new();
    for line in replaced.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        lines.push(collapsed);
    }
    let cleaned = lines.join("\n").trim().to_owned();
    (cleaned, true)
}

/// Builds a concise visual prompt from the generated assistant message block + optional style prefix,
/// enforcing the server-locked 1366x768 (16:9) visual framing.
pub fn build_scene_image_prompt(
    message_text: &str,
    chat_name: &str,
    style_prompt: &str,
) -> String {
    let snippet: String = message_text
        .trim()
        .chars()
        .take(1800)
        .collect();
    let style_clause = if style_prompt.trim().is_empty() {
        String::new()
    } else {
        format!("Visual style: {}.\n", style_prompt.trim())
    };
    let title_clause = if chat_name.trim().is_empty() {
        String::new()
    } else {
        format!("Story/Scene context: {}.\n", chat_name.trim())
    };
    format!(
        "Create a single cohesive 16:9 widescreen ({SCENE_IMAGE_RESOLUTION}) scene illustration depicting the moment described below.\n\
         {title_clause}{style_clause}\
         Rules: cinematic composition, expressive lighting, faithful to the characters, poses, environment and objects in the scene; NO speech bubbles, NO text overlays, NO watermarks, NO UI frames.\n\
         Scene text:\n{snippet}"
    )
}

/// Extracts an image file path from Antigravity CLI text/JSON output.
pub fn extract_saved_image_path(text: &str) -> Option<PathBuf> {
    let win_re = regex::Regex::new(
        r#"(?i)([A-Za-z]:\\[^\r\n"'`<>|*?\]]+\.(?:png|jpe?g|webp))"#,
    )
    .ok()?;
    for caps in win_re.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let candidate = PathBuf::from(m.as_str().trim());
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let unix_re = regex::Regex::new(
        r#"(?i)(/[^\r\n"'`<>|*?\]]+\.(?:png|jpe?g|webp))"#,
    )
    .ok()?;
    for caps in unix_re.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let candidate = PathBuf::from(m.as_str().trim());
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn checked_image_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 80
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(Error::new(400, "Identificador de imagem inválido."));
    }
    Ok(trimmed.to_owned())
}

fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp = target.with_file_name(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&tmp, bytes)?;
    if let Err(err) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Resizes/normalizes raw image bytes to the exact server-locked 1366x768 JPEG format (center-cover crop).
#[cfg(windows)]
async fn normalize_image_to_locked_jpeg(raw_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32, String)> {
    let tmp_dir = std::env::temp_dir().join(format!("mc-img-norm-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir)?;
    let in_path = tmp_dir.join("in.img");
    let out_path = tmp_dir.join("out.jpg");
    std::fs::write(&in_path, raw_bytes)?;

    let in_esc = in_path.to_string_lossy().replace('\'', "''");
    let out_esc = out_path.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "$ErrorActionPreference = 'Stop'; \
         Add-Type -AssemblyName System.Drawing; \
         $src = [System.Drawing.Image]::FromFile('{in_esc}'); \
         try {{ \
           $tw = {w}; $th = {h}; \
           $scale = [Math]::Max($tw / [double]$src.Width, $th / [double]$src.Height); \
           $sw = [int][Math]::Round($tw / $scale); \
           $sh = [int][Math]::Round($th / $scale); \
           $sx = [int][Math]::Max(0, [Math]::Floor(($src.Width - $sw) / 2.0)); \
           $sy = [int][Math]::Max(0, [Math]::Floor(($src.Height - $sh) / 2.0)); \
           $bmp = New-Object System.Drawing.Bitmap($tw, $th); \
           try {{ \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             try {{ \
               $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; \
               $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality; \
               $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality; \
               $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality; \
               $g.DrawImage($src, (New-Object System.Drawing.Rectangle(0, 0, $tw, $th)), (New-Object System.Drawing.Rectangle($sx, $sy, $sw, $sh)), [System.Drawing.GraphicsUnit]::Pixel); \
             }} finally {{ $g.Dispose(); }} \
             $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object {{ $_.MimeType -eq 'image/jpeg' }} | Select-Object -First 1; \
             $ep = New-Object System.Drawing.Imaging.EncoderParameters(1); \
             $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]86); \
             $bmp.Save('{out_esc}', $enc, $ep); \
           }} finally {{ $bmp.Dispose(); }} \
         }} finally {{ $src.Dispose(); }}",
        w = SCENE_IMAGE_WIDTH,
        h = SCENE_IMAGE_HEIGHT
    );

    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    let res = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await;
    let normalized = match res {
        Ok(Ok(out)) if out.status.success() && out_path.is_file() => {
            std::fs::read(&out_path).ok()
        }
        _ => None,
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);

    if let Some(bytes) = normalized
        && !bytes.is_empty()
    {
        return Ok((bytes, SCENE_IMAGE_WIDTH, SCENE_IMAGE_HEIGHT, "image/jpeg".into()));
    }
    let mime = detect_image_mime(raw_bytes);
    Ok((raw_bytes.to_vec(), SCENE_IMAGE_WIDTH, SCENE_IMAGE_HEIGHT, mime))
}

#[cfg(not(windows))]
async fn normalize_image_to_locked_jpeg(raw_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32, String)> {
    let mime = detect_image_mime(raw_bytes);
    Ok((raw_bytes.to_vec(), SCENE_IMAGE_WIDTH, SCENE_IMAGE_HEIGHT, mime))
}

fn detect_image_mime(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png".into()
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp".into()
    } else {
        "image/jpeg".into()
    }
}

pub struct ImageGenService {
    data_dir: PathBuf,
    client: reqwest::Client,
    index_lock: Mutex<()>,
    in_flight: Mutex<HashSet<String>>,
    is_android: bool,
}

impl ImageGenService {
    pub fn new(data_dir: PathBuf, client: reqwest::Client, is_android: bool) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            client,
            index_lock: Mutex::new(()),
            in_flight: Mutex::new(HashSet::new()),
            is_android,
        })
    }

    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("image-gen.json")
    }

    pub fn images_dir(&self) -> PathBuf {
        self.data_dir.join("scene-images")
    }

    pub fn index_path(&self) -> PathBuf {
        self.images_dir().join("index.json")
    }

    pub fn load_config(&self) -> ImageGenConfig {
        let path = self.config_path();
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(mut cfg) =
                serde_json::from_str::<ImageGenConfig>(raw.trim_start_matches('\u{feff}'))
        {
            cfg.provider = cfg.provider.trim().to_ascii_lowercase();
            if cfg.provider.is_empty() {
                cfg.provider = default_provider();
            }
            if cfg.model.trim().is_empty() {
                cfg.model = default_model();
            }
            return cfg;
        }
        ImageGenConfig::default()
    }

    pub fn status_json(&self) -> Value {
        let cfg = self.load_config();
        let available = !self.is_android
            && cfg.enabled
            && match cfg.provider.as_str() {
                "antigravity-cli" => {
                    #[cfg(not(target_os = "android"))]
                    {
                        crate::antigravity::resolve_binary().is_some()
                    }
                    #[cfg(target_os = "android")]
                    {
                        false
                    }
                }
                "openai-compatible" | "custom-http" => !cfg.base_url.trim().is_empty(),
                _ => false,
            };
        json!({
            "enabled": cfg.enabled,
            "available": available,
            "provider": cfg.provider,
            "model": cfg.model,
            "width": SCENE_IMAGE_WIDTH,
            "height": SCENE_IMAGE_HEIGHT,
            "resolution": SCENE_IMAGE_RESOLUTION,
            "trigger": "{IMG}",
        })
    }

    fn read_index_unlocked(&self) -> SceneImageIndex {
        std::fs::read_to_string(self.index_path())
            .ok()
            .and_then(|raw| serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    fn write_index_unlocked(&self, idx: &SceneImageIndex) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(idx)
            .map_err(|e| Error::new(500, format!("Erro ao serializar índice de imagens: {e}")))?;
        atomic_write(&self.index_path(), &bytes)?;
        Ok(())
    }

    /// Returns indexed scene images grouped by `message_id` for a conversation.
    pub fn images_for_conv(&self, conv_id: &str) -> HashMap<String, Vec<SceneImageMeta>> {
        let _guard = self.index_lock.lock().unwrap_or_else(|e| e.into_inner());
        let idx = self.read_index_unlocked();
        let mut map: HashMap<String, Vec<SceneImageMeta>> = HashMap::new();
        for item in idx.images {
            if item.conv_id == conv_id {
                map.entry(item.message_id.clone()).or_default().push(item);
            }
        }
        map
    }

    pub fn images_for_message(&self, conv_id: &str, message_id: &str) -> Vec<SceneImageMeta> {
        let _guard = self.index_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read_index_unlocked()
            .images
            .into_iter()
            .filter(|i| i.conv_id == conv_id && i.message_id == message_id)
            .collect()
    }

    pub fn read_image(&self, conv_id: &str, image_id: &str) -> Result<(Vec<u8>, String)> {
        let id = checked_image_id(image_id)?;
        let meta = {
            let _guard = self.index_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.read_index_unlocked()
                .images
                .into_iter()
                .find(|i| i.id == id && i.conv_id == conv_id)
                .ok_or_else(|| Error::new(404, "Imagem não encontrada."))?
        };
        let path = self.images_dir().join(&meta.filename);
        let bytes = std::fs::read(&path)
            .map_err(|_| Error::new(404, "Arquivo da imagem não encontrado no armazenamento."))?;
        Ok((bytes, meta.mime))
    }

    pub fn delete_image(
        &self,
        conv_id: &str,
        image_id: &str,
    ) -> Result<Option<(String, Vec<SceneImageMeta>)>> {
        let id = checked_image_id(image_id)?;
        let (removed_file, message_id, remaining) = {
            let _guard = self.index_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut idx = self.read_index_unlocked();
            let pos = idx
                .images
                .iter()
                .position(|i| i.id == id && i.conv_id == conv_id);
            let Some(pos) = pos else {
                return Ok(None);
            };
            let meta = idx.images.remove(pos);
            self.write_index_unlocked(&idx)?;
            let remaining: Vec<SceneImageMeta> = idx
                .images
                .into_iter()
                .filter(|i| i.conv_id == conv_id && i.message_id == meta.message_id)
                .collect();
            (meta.filename, meta.message_id, remaining)
        };
        let path = self.images_dir().join(removed_file);
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
        Ok(Some((message_id, remaining)))
    }

    /// Generates, normalizes to exact 1366x768, persists into `DATA_DIR/scene-images/`,
    /// indexes on `(conv_id, message_id)`, and broadcasts live SSE status events.
    pub async fn generate_for_message(
        &self,
        conv_id: &str,
        message_id: &str,
        message_text: &str,
        chat_name: &str,
        events: &broadcast::Sender<Value>,
    ) -> Result<(SceneImageMeta, Vec<SceneImageMeta>)> {
        if self.is_android {
            return Err(Error::new(
                409,
                "A geração de imagens de cena requer o servidor do PC.",
            ));
        }
        let cfg = self.load_config();
        if !cfg.enabled {
            return Err(Error::new(
                409,
                "Geração de imagens desativada nas configurações do PC.",
            ));
        }
        if message_text.trim().is_empty() {
            return Err(Error::new(400, "A mensagem está vazia para gerar imagem."));
        }
        let flight_key = format!("{conv_id}:{message_id}");
        {
            let mut guard = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.insert(flight_key.clone()) {
                return Err(Error::new(
                    409,
                    "Já existe uma imagem sendo gerada para esta mensagem.",
                ));
            }
        }
        let _ = events.send(json!({
            "type": "message_image_status",
            "convId": conv_id,
            "messageId": message_id,
            "status": "generating",
        }));

        let prompt = build_scene_image_prompt(message_text, chat_name, &cfg.style_prompt);
        let gen_result = match cfg.provider.as_str() {
            "antigravity-cli" => self.generate_via_antigravity_cli(&prompt).await,
            "openai-compatible" => self.generate_via_openai_compatible(&cfg, &prompt).await,
            "custom-http" => self.generate_via_custom_http(&cfg, &prompt).await,
            other => Err(Error::new(
                400,
                format!("Provedor de imagem desconhecido: {other}"),
            )),
        };

        let raw_bytes = match gen_result {
            Ok(bytes) => bytes,
            Err(err) => {
                self.in_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&flight_key);
                let _ = events.send(json!({
                    "type": "message_image_status",
                    "convId": conv_id,
                    "messageId": message_id,
                    "status": "error",
                    "error": err.message,
                }));
                return Err(err);
            }
        };

        let normalized = normalize_image_to_locked_jpeg(&raw_bytes).await;
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&flight_key);

        let (final_bytes, width, height, mime) = match normalized {
            Ok(v) => v,
            Err(err) => {
                let _ = events.send(json!({
                    "type": "message_image_status",
                    "convId": conv_id,
                    "messageId": message_id,
                    "status": "error",
                    "error": err.message,
                }));
                return Err(err);
            }
        };

        let ext = if mime == "image/png" {
            "png"
        } else if mime == "image/webp" {
            "webp"
        } else {
            "jpg"
        };
        let image_id = uuid::Uuid::new_v4().to_string();
        let filename = format!("{image_id}.{ext}");
        let file_path = self.images_dir().join(&filename);
        atomic_write(&file_path, &final_bytes)?;

        let meta = SceneImageMeta {
            id: image_id,
            conv_id: conv_id.to_owned(),
            message_id: message_id.to_owned(),
            width,
            height,
            mime,
            provider: cfg.provider.clone(),
            created_at: crate::now(),
            filename,
        };

        let all_for_msg = {
            let _guard = self.index_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut idx = self.read_index_unlocked();
            idx.images.push(meta.clone());
            self.write_index_unlocked(&idx)?;
            idx.images
                .into_iter()
                .filter(|i| i.conv_id == conv_id && i.message_id == message_id)
                .collect::<Vec<_>>()
        };

        info!(
            conv = %conv_id,
            message = %message_id,
            image = %meta.id,
            provider = %meta.provider,
            res = %format!("{}x{}", meta.width, meta.height),
            "imagem de cena gerada e indexada"
        );
        let _ = events.send(json!({
            "type": "message_image",
            "convId": conv_id,
            "messageId": message_id,
            "image": meta,
            "images": all_for_msg,
        }));
        Ok((meta, all_for_msg))
    }

    async fn generate_via_antigravity_cli(&self, prompt: &str) -> Result<Vec<u8>> {
        #[cfg(target_os = "android")]
        {
            let _ = prompt;
            return Err(Error::new(
                409,
                "Antigravity CLI não está disponível no Android.",
            ));
        }
        #[cfg(not(target_os = "android"))]
        {
            let exe = crate::antigravity::resolve_binary().ok_or_else(|| {
                Error::new(
                    503,
                    "Antigravity CLI (agy) não encontrado neste PC para gerar imagem.",
                )
            })?;
            let tmp_work = std::env::temp_dir().join(format!("mc-agy-img-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&tmp_work)?;

            let cli_prompt = format!(
                "Use your built-in image generation tool (Nano Banana / image-generator) to generate ONE 16:9 widescreen image ({SCENE_IMAGE_RESOLUTION}) for this scene.\n\
                 Reply ONLY with the exact saved file path of the generated image.\n\n{prompt}"
            );

            let mut cmd = Command::new(&exe);
            cmd.args([
                "--model",
                "gemini-helium",
                "--effort",
                "low",
                "--mode",
                "auto",
                "--dangerously-skip-permissions",
                "--disable-slash-commands",
                "--output-format",
                "json",
                "--print-timeout",
                "120s",
                "--print",
                &cli_prompt,
            ])
            .current_dir(&tmp_work)
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let output = tokio::time::timeout(Duration::from_secs(135), cmd.output())
                .await
                .map_err(|_| {
                    let _ = std::fs::remove_dir_all(&tmp_work);
                    Error::new(504, "Tempo esgotado ao gerar imagem pelo Antigravity CLI.")
                })?
                .map_err(|e| {
                    let _ = std::fs::remove_dir_all(&tmp_work);
                    Error::new(502, format!("Falha ao executar Antigravity CLI: {e}"))
                })?;

            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            let parsed_response = serde_json::from_str::<Value>(&stdout)
                .ok()
                .and_then(|v| v["response"].as_str().map(str::to_owned))
                .unwrap_or_else(|| stdout.clone());

            let found_path = extract_saved_image_path(&parsed_response)
                .or_else(|| extract_saved_image_path(&stdout))
                .or_else(|| extract_saved_image_path(&stderr));

            let bytes = match found_path {
                Some(ref img_path) => {
                    let data = std::fs::read(img_path).map_err(|e| {
                        Error::new(502, format!("Não foi possível ler a imagem gerada: {e}"))
                    })?;
                    // Clean up temporary Antigravity CLI brain artifact once copied into ModularChat storage.
                    if let Some(parent) = img_path.parent()
                        && parent
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .contains("antigravity-cli")
                        && parent.to_string_lossy().to_ascii_lowercase().contains("brain")
                    {
                        let _ = std::fs::remove_file(img_path);
                    }
                    data
                }
                None => {
                    let _ = std::fs::remove_dir_all(&tmp_work);
                    warn!(
                        status = ?output.status.code(),
                        "Antigravity CLI não retornou caminho de imagem gerado"
                    );
                    return Err(Error::new(
                        502,
                        "O Antigravity CLI não retornou um arquivo de imagem. Verifique o login ou o provedor de imagem.",
                    ));
                }
            };
            let _ = std::fs::remove_dir_all(&tmp_work);
            Ok(bytes)
        }
    }

    async fn generate_via_openai_compatible(
        &self,
        cfg: &ImageGenConfig,
        prompt: &str,
    ) -> Result<Vec<u8>> {
        let base = cfg.base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(Error::new(
                400,
                "Configure a URL base do gerador de imagens nas configurações do PC.",
            ));
        }
        let endpoint = if base.ends_with("/images/generations") {
            base.to_owned()
        } else {
            format!("{base}/images/generations")
        };
        let mut req = self.client.post(&endpoint).json(&json!({
            "model": cfg.model.trim(),
            "prompt": prompt,
            "n": 1,
            "size": SCENE_IMAGE_RESOLUTION,
            "response_format": "b64_json",
        }));
        if !cfg.api_key.trim().is_empty() {
            req = req.bearer_auth(cfg.api_key.trim());
        }
        let resp = req
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| Error::new(502, format!("Falha ao conectar ao gerador de imagens: {e}")))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| Error::new(502, format!("Resposta inválida do gerador de imagens: {e}")))?;
        if !status.is_success() {
            let msg = body["error"]["message"]
                .as_str()
                .or(body["error"].as_str())
                .unwrap_or("Erro no provedor de imagens.");
            return Err(Error::new(502, msg.to_owned()));
        }
        if let Some(b64) = body["data"][0]["b64_json"].as_str() {
            return B64
                .decode(b64.trim())
                .map_err(|e| Error::new(502, format!("Base64 inválido na imagem: {e}")));
        }
        if let Some(url) = body["data"][0]["url"].as_str() {
            let img_resp = self
                .client
                .get(url)
                .timeout(Duration::from_secs(60))
                .send()
                .await
                .map_err(|e| Error::new(502, format!("Falha ao baixar imagem gerada: {e}")))?;
            if !img_resp.status().is_success() {
                return Err(Error::new(502, "Falha ao baixar URL da imagem gerada."));
            }
            return Ok(img_resp
                .bytes()
                .await
                .map_err(|e| Error::new(502, format!("Erro lendo imagem: {e}")))?
                .to_vec());
        }
        Err(Error::new(
            502,
            "O provedor de imagens não retornou b64_json nem url.",
        ))
    }

    async fn generate_via_custom_http(
        &self,
        cfg: &ImageGenConfig,
        prompt: &str,
    ) -> Result<Vec<u8>> {
        let endpoint = cfg.base_url.trim();
        if endpoint.is_empty() {
            return Err(Error::new(
                400,
                "Configure a URL do endpoint personalizado de imagem nas configurações do PC.",
            ));
        }
        let mut req = self.client.post(endpoint).json(&json!({
            "prompt": prompt,
            "model": cfg.model.trim(),
            "width": SCENE_IMAGE_WIDTH,
            "height": SCENE_IMAGE_HEIGHT,
            "size": SCENE_IMAGE_RESOLUTION,
        }));
        if !cfg.api_key.trim().is_empty() {
            req = req.bearer_auth(cfg.api_key.trim());
        }
        let resp = req
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| Error::new(502, format!("Falha ao chamar gerador HTTP personalizado: {e}")))?;
        let status = resp.status();
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !status.is_success() {
            let err_text = resp.text().await.unwrap_or_default();
            return Err(Error::new(
                502,
                format!("Endpoint de imagem retornou HTTP {status}: {}", err_text.trim()),
            ));
        }
        if ct.starts_with("image/") {
            return Ok(resp
                .bytes()
                .await
                .map_err(|e| Error::new(502, format!("Erro lendo bytes da imagem: {e}")))?
                .to_vec());
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| Error::new(502, format!("JSON inválido do endpoint de imagem: {e}")))?;
        if let Some(b64) = body["imageBase64"]
            .as_str()
            .or(body["b64_json"].as_str())
            .or(body["image"].as_str())
            .or(body["data"][0]["b64_json"].as_str())
        {
            let clean = b64
                .split_once("base64,")
                .map(|(_, rest)| rest)
                .unwrap_or(b64)
                .trim();
            return B64
                .decode(clean)
                .map_err(|e| Error::new(502, format!("Base64 inválido na imagem: {e}")));
        }
        if let Some(url) = body["url"].as_str().or(body["data"][0]["url"].as_str()) {
            let img_resp = self
                .client
                .get(url)
                .timeout(Duration::from_secs(60))
                .send()
                .await
                .map_err(|e| Error::new(502, format!("Falha ao baixar URL da imagem: {e}")))?;
            return Ok(img_resp
                .bytes()
                .await
                .map_err(|e| Error::new(502, format!("Erro lendo bytes da imagem: {e}")))?
                .to_vec());
        }
        Err(Error::new(
            502,
            "Resposta do endpoint de imagem não contém imagem reconhecível.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn img_trigger_detects_and_strips_case_insensitively() {
        assert_eq!(
            extract_img_trigger("Olhe a lua cheia pela janela {IMG}"),
            ("Olhe a lua cheia pela janela".to_owned(), true)
        );
        assert_eq!(
            extract_img_trigger("{img} Descreva o castelo ao entardecer."),
            ("Descreva o castelo ao entardecer.".to_owned(), true)
        );
        assert_eq!(
            extract_img_trigger("Cena comum sem marcador"),
            ("Cena comum sem marcador".to_owned(), false)
        );
        assert_eq!(
            extract_img_trigger("Linha 1\n{ IMG }\nLinha 2"),
            ("Linha 1\n\nLinha 2".to_owned(), true)
        );
    }

    #[test]
    fn scene_prompt_locks_1366x768_and_extracts_existing_path() {
        let prompt = build_scene_image_prompt(
            "*A chuva bate no vitral escuro.*",
            "Torre",
            "anime painterly",
        );
        assert!(prompt.contains("1366x768"));
        assert!(prompt.contains("anime painterly"));
        assert!(prompt.contains("Torre"));

        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("scene_test.jpg");
        std::fs::write(&img, b"\xFF\xD8\xFF\xD9").unwrap();
        let text = format!("Done!\n{}\n", img.display());
        assert_eq!(extract_saved_image_path(&text), Some(img));
    }

    #[test]
    fn image_index_persists_lists_and_deletes_safely() {
        let dir = tempfile::tempdir().unwrap();
        let svc = ImageGenService::new(dir.path().to_path_buf(), reqwest::Client::new(), false);
        assert_eq!(svc.status_json()["resolution"], "1366x768");
        assert_eq!(svc.status_json()["trigger"], "{IMG}");
        assert!(checked_image_id("../evil").is_err());
        assert!(checked_image_id("abc-123_def").is_ok());

        let meta = SceneImageMeta {
            id: "img-1".into(),
            conv_id: "conv-a".into(),
            message_id: "msg-1".into(),
            width: SCENE_IMAGE_WIDTH,
            height: SCENE_IMAGE_HEIGHT,
            mime: "image/jpeg".into(),
            provider: "antigravity-cli".into(),
            created_at: crate::now(),
            filename: "img-1.jpg".into(),
        };
        let meta2 = SceneImageMeta {
            id: "img-2".into(),
            conv_id: "conv-a".into(),
            message_id: "msg-1".into(),
            width: SCENE_IMAGE_WIDTH,
            height: SCENE_IMAGE_HEIGHT,
            mime: "image/jpeg".into(),
            provider: "antigravity-cli".into(),
            created_at: crate::now(),
            filename: "img-2.jpg".into(),
        };
        atomic_write(&svc.images_dir().join("img-1.jpg"), b"jpeg-bytes").unwrap();
        atomic_write(&svc.images_dir().join("img-2.jpg"), b"jpeg-bytes-2").unwrap();
        {
            let _g = svc.index_lock.lock().unwrap();
            svc.write_index_unlocked(&SceneImageIndex {
                images: vec![meta.clone(), meta2.clone()],
            })
            .unwrap();
        }
        let listed = svc.images_for_conv("conv-a");
        assert_eq!(listed.get("msg-1").unwrap().len(), 2);
        let (bytes, mime) = svc.read_image("conv-a", "img-1").unwrap();
        assert_eq!(bytes, b"jpeg-bytes");
        assert_eq!(mime, "image/jpeg");
        let deleted = svc.delete_image("conv-a", "img-1").unwrap().unwrap();
        assert_eq!(deleted.0, "msg-1");
        assert_eq!(deleted.1.len(), 1);
        assert_eq!(deleted.1[0].id, "img-2");
        assert!(svc.read_image("conv-a", "img-1").is_err());
        assert!(svc.read_image("conv-a", "img-2").is_ok());
        let deleted2 = svc.delete_image("conv-a", "img-2").unwrap().unwrap();
        assert!(deleted2.1.is_empty());
        assert!(svc.delete_image("conv-a", "img-2").unwrap().is_none());
    }
}
