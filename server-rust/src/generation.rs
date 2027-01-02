//! Detached generation supervision. Slow/disconnected consumers cannot cancel a turn.
use crate::{
    Error, Result,
    config::Config,
    context,
    local::LocalModels,
    presets, review, rules, s,
    store::{FinishRequest, Request, Store, TurnMode, TurnRequest},
    style_policy,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::{Mutex, Notify, OwnedSemaphorePermit, Semaphore, broadcast, watch};
use tracing::{info, warn};

#[derive(Clone, Default)]
pub struct Locks(Arc<Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>>);
impl Locks {
    pub async fn get(&self, id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.0.lock().await;
        locks.retain(|_, v| v.strong_count() > 0);
        if let Some(lock) = locks.get(id).and_then(std::sync::Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(Mutex::new(()));
        locks.insert(id.to_owned(), Arc::downgrade(&lock));
        lock
    }
}

#[derive(Default)]
pub struct Output {
    pub buffer: String,
    /// UTF-16 length of `buffer`, kept in step by `append`/`replace` (never rescanned per wake).
    pub units: usize,
    /// Bumped when the text is replaced instead of appended: cursors that cached a byte position must rescan.
    pub epoch: u64,
    pub context: Value,
    /// Bumped on every change of `context`; each consumer sends the report only when it moved.
    pub context_rev: u64,
    pub final_event: Option<Value>,
}
impl Output {
    fn new(buffer: String, context: Value, final_event: Option<Value>) -> Self {
        Self {
            units: rules::utf16_len(&buffer),
            buffer,
            epoch: 0,
            context_rev: u64::from(!context.is_null()),
            context,
            final_event,
        }
    }
    fn append(&mut self, text: &str) {
        self.buffer.push_str(text);
        self.units += rules::utf16_len(text);
    }
    fn replace(&mut self, text: String) {
        self.units = rules::utf16_len(&text);
        self.buffer = text;
        self.epoch += 1;
    }
    fn set_context(&mut self, value: Value) {
        self.context = value;
        self.context_rev += 1;
    }
}
/// Where one consumer (an SSE stream) is in the output: the UTF-16 offset it already received, the matching byte
/// position (valid while the text is only appended to) and the last context report it was sent.
#[derive(Clone, Copy, Default)]
pub struct Cursor {
    offset: usize,
    byte: usize,
    epoch: u64,
    context_rev: u64,
}
/// Byte index of the first char that starts at or after the UTF-16 `offset`.
fn start_byte(text: &str, offset: usize) -> usize {
    let at = rules::byte_at(text, offset);
    if rules::utf16_len(&text[..at]) == offset {
        at
    } else {
        // the offset splits a surrogate pair: that char was already (partly) delivered
        at + text[at..].chars().next().map_or(0, char::len_utf8)
    }
}
/// Context report as stored and streamed: counters only. The ID lists of the memories/episodes that went into the
/// prompt are diagnostics (nothing in the client reads them) and stay out unless `MC_DEBUG_CONTEXT=1`.
fn public_report(report: &Value) -> Value {
    let mut out = report.clone();
    if !crate::config::debug_context()
        && let Some(map) = out.as_object_mut()
    {
        for (list, count) in [
            ("memoriesIncluded", "memoriesCount"),
            ("episodesIncluded", "episodesCount"),
        ] {
            if let Some(items) = map.remove(list) {
                map.insert(count.into(), json!(items.as_array().map_or(0, Vec::len)));
            }
        }
    }
    out
}
/// Ack of a generation that is already persisted: identifiers, mode and status. The text itself travels as the
/// `delta` of the same stream, so `content`/`usage` are not repeated here.
fn replay_ack(old: &Value) -> Value {
    let mut ack = serde_json::Map::new();
    for key in [
        "generationId",
        "convId",
        "opId",
        "mode",
        "status",
        "interactionId",
        "partId",
        "versionId",
        "error",
        "userMessage",
        "revision",
    ] {
        if let Some(value) = old.get(key) {
            ack.insert(key.into(), value.clone());
        }
    }
    ack.insert("replay".into(), json!(true));
    Value::Object(ack)
}
/// Upstream error text is cut before it is stored or sent to the client.
fn clipped(text: &str) -> &str {
    rules::clip(text, 300)
}
pub struct Generation {
    pub id: String,
    pub conv: String,
    pub version: String,
    pub part: String,
    pub interaction: String,
    pub mode: String,
    pub ack: Value,
    pub output: Mutex<Output>,
    pub wake: broadcast::Sender<()>,
    cancel: watch::Sender<bool>,
    _cancel_keepalive: watch::Receiver<bool>,
    shutdown: watch::Receiver<bool>,
    pub ended: Notify,
    pub created: Instant,
    /// Hard cut (UTF-16) of the generated text: the configured size, or 135% of it in "target" mode.
    pub bot_limit: usize,
}
impl Generation {
    pub fn info(&self) -> Value {
        json!({"id":self.id,"generationId":self.id,"versionId":self.version,"partId":self.part,"interactionId":self.interaction,"mode":self.mode,"status":"running","opId":self.ack["opId"]})
    }
    pub fn is_cancelled(&self) -> bool {
        *self.cancel.borrow() || *self.shutdown.borrow()
    }
    fn cancelled(&self) -> impl std::future::Future<Output = ()> + Send {
        let mut cancel_rx = self.cancel.subscribe();
        let mut shutdown_rx = self.shutdown.clone();
        async move {
            if *cancel_rx.borrow() || *shutdown_rx.borrow() {
                return;
            }
            tokio::select! {
                _ = cancel_rx.wait_for(|v| *v) => {},
                _ = shutdown_rx.wait_for(|v| *v) => {},
            }
        }
    }
    pub async fn snapshot(&self, cursor: &mut Cursor, ack: bool) -> Vec<Value> {
        let state = self.output.lock().await;
        let mut events = Vec::new();
        if ack {
            events.push(json!({"ack":self.ack}));
            // the ack already carries the first report; later ones go out as `context` events only when they change
            cursor.context_rev = u64::from(!self.ack["context"].is_null());
        }
        if state.units > cursor.offset {
            let from = if cursor.epoch == state.epoch && cursor.byte <= state.buffer.len() {
                cursor.byte
            } else {
                start_byte(&state.buffer, cursor.offset)
            };
            events.push(json!({"delta":&state.buffer[from..],"offset":state.units,"resumed":ack}));
            *cursor = Cursor {
                offset: state.units,
                byte: state.buffer.len(),
                epoch: state.epoch,
                context_rev: cursor.context_rev,
            };
        }
        if !state.context.is_null() && state.context_rev > cursor.context_rev {
            events.push(json!({"context":state.context}));
            cursor.context_rev = state.context_rev;
        }
        if let Some(final_event) = &state.final_event {
            events.push(final_event.clone());
        }
        events
    }
}
#[derive(Clone)]
pub struct Manager {
    pub store: Store,
    pub local: LocalModels,
    pub client: reqwest::Client,
    pub config: Config,
    pub providers: crate::providers::RuntimeProviders,
    pub antigravity: crate::antigravity::AntigravityClient,
    pub image_gen: Arc<crate::image_gen::ImageGenService>,
    pub events: broadcast::Sender<Value>,
    pub jobs: Arc<Notify>,
    pub locks: Locks,
    active: Arc<Mutex<HashMap<String, Arc<Generation>>>>,
    cancelled_ops: Arc<Mutex<VecDeque<(String, String)>>>,
    start_gate: Arc<Mutex<()>>,
    shutting_down: watch::Sender<bool>,
    _shutting_down_keepalive: watch::Receiver<bool>,
    slots: Arc<Semaphore>,
    validation: Arc<Mutex<ValidationCache>>,
}
/// `route-validation.json` as last read: reloaded only when the file's modification time changes.
#[derive(Default)]
struct ValidationCache {
    loaded: bool,
    modified: Option<SystemTime>,
    value: Arc<Value>,
}
impl Manager {
    pub fn new(
        store: Store,
        local: LocalModels,
        client: reqwest::Client,
        config: Config,
        events: broadcast::Sender<Value>,
        jobs: Arc<Notify>,
    ) -> Self {
        let slots = Arc::new(Semaphore::new(config.max_generations));
        let (shutting_down, _shutting_down_keepalive) = watch::channel(false);
        let providers = if config.is_android() {
            crate::providers::RuntimeProviders::new_for_android(config.providers.clone())
        } else {
            crate::providers::RuntimeProviders::new(config.providers.clone())
        };
        let antigravity = crate::antigravity::AntigravityClient::new(&config);
        let image_gen =
            crate::image_gen::ImageGenService::new(config.data_dir.clone(), client.clone(), config.is_android());
        Self {
            store,
            local,
            client,
            config,
            providers,
            antigravity,
            image_gen,
            events,
            jobs,
            locks: Locks::default(),
            active: Arc::default(),
            cancelled_ops: Arc::default(),
            start_gate: Arc::default(),
            shutting_down,
            _shutting_down_keepalive,
            slots,
            validation: Arc::default(),
        }
    }
    pub fn available_slots(&self) -> usize {
        self.slots.available_permits()
    }
    /// Route validation data. A turn only stats the file (async); it is read and parsed again when the file changed.
    pub async fn validation(&self) -> Arc<Value> {
        let file = self.config.data_dir.join("route-validation.json");
        let modified = tokio::fs::metadata(&file)
            .await
            .ok()
            .and_then(|m| m.modified().ok());
        let mut cache = self.validation.lock().await;
        if !cache.loaded || cache.modified != modified {
            cache.value = Arc::new(
                read_validation(&file).await
                    .unwrap_or(json!({"routes":{}})),
            );
            cache.modified = modified;
            cache.loaded = true;
        }
        cache.value.clone()
    }
    pub async fn busy(&self) -> Vec<String> {
        self.active.lock().await.keys().cloned().collect()
    }
    pub async fn busy_ids(&self) -> Vec<String> {
        self.busy().await
    }
    pub async fn get(&self, conv: &str, gid: Option<&str>) -> Option<Arc<Generation>> {
        if let Some(g) = self
            .active
            .lock()
            .await
            .get(conv)
            .filter(|g| gid.is_none_or(|id| g.id == id))
        {
            return Some(g.clone());
        }
        None
    }
    pub async fn sync_character(&self, conv: &str) -> Result<()> {
        if crate::api::sync_character(&self.store, &self.config, conv).await? {
            self.jobs.notify_one();
        }
        Ok(())
    }
    async fn mark_op_cancelled(&self, conv: &str, op_id: &str) {
        let mut ops = self.cancelled_ops.lock().await;
        if !ops.iter().any(|(c, o)| c == conv && o == op_id) {
            if ops.len() >= 64 {
                ops.pop_front();
            }
            ops.push_back((conv.to_owned(), op_id.to_owned()));
        }
    }
    async fn is_op_cancelled(&self, conv: &str, op_id: Option<&str>) -> bool {
        let Some(op) = op_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return false;
        };
        let ops = self.cancelled_ops.lock().await;
        ops.iter().any(|(c, o)| c == conv && o == op)
    }
    pub async fn start(&self, mut req: TurnRequest) -> Result<(Arc<Generation>, bool)> {
        let _gate = self.start_gate.lock().await;
        if *self.shutting_down.borrow() {
            return Err(Error::new(503, "Servidor em encerramento."));
        }
        let conv_lock = self.locks.get(&req.conv_id).await;
        let _conv_guard = conv_lock.lock().await;
        if self
            .is_op_cancelled(&req.conv_id, req.op_id.as_deref())
            .await
        {
            return Err(Error::new(499, "Geração cancelada.").extra("code", "GENERATION_CANCELLED"));
        }
        if let Some(op) = req.op_id.as_ref().filter(|s| !s.is_empty()) {
            let old = self
                .store
                .call(Request::GenerationByOp {
                    conv_id: req.conv_id.clone(),
                    op_id: op.clone(),
                })
                .await?;
            if !old.is_null() {
                if let Some(g) = self.get(&req.conv_id, old["generationId"].as_str()).await {
                    return Ok((g, true));
                }
                let (wake, _) = broadcast::channel(32);
                let (cancel, _cancel_keepalive) = watch::channel(false);
                return Ok((
                    Arc::new(Generation {
                        id: s(&old, "generationId"),
                        conv: req.conv_id.clone(),
                        version: s(&old, "versionId"),
                        part: s(&old, "partId"),
                        interaction: s(&old, "interactionId"),
                        mode: s(&old, "mode"),
                        ack: replay_ack(&old),
                        output: Mutex::new(Output::new(
                            s(&old, "content"),
                            Value::Null,
                            Some(json!({"done":true,"status":old["status"],"replay":true})),
                        )),
                        wake,
                        cancel,
                        _cancel_keepalive,
                        shutdown: self.shutting_down.subscribe(),
                        ended: Notify::new(),
                        created: Instant::now(),
                        bot_limit: rules::REPLY_STORE_LIMIT,
                    }),
                    true,
                ));
            }
        }
        if let Some(g) = self.active.lock().await.get(&req.conv_id) {
            return Err(Error::new(409, "Já existe uma resposta em andamento.")
                .extra("generationId", json!(g.id)));
        }
        // With the conversation lock held and no live runner, a `running` row is an orphan (its runner failed
        // before registering or finalizing). Left alone it answered 409 to every send until a restart.
        self.store.call(Request::RecoverConversation(req.conv_id.clone())).await?;
        let provider_snapshot = self.providers.snapshot();
        if provider_snapshot.is_none()
            && !self.antigravity.is_available()
            && !self.config.is_android()
        {
            return Err(Error::new(
                503,
                "Geração experimental desabilitada; habilite apenas um upstream explícito.",
            ));
        }
        let permit = self.slots.clone().try_acquire_owned().map_err(|_| {
            Error::new(503, "Limite global de gerações atingido.")
                .extra("code", "GENERATION_OVERLOADED")
        })?;
        self.sync_character(&req.conv_id).await?;
        let conv = self
            .store
            .call(Request::GetMeta(req.conv_id.clone()))
            .await?;
        let mut auto_image = false;
        if matches!(req.mode, TurnMode::Send | TurnMode::Edit) {
            let (cleaned, triggered) = crate::image_gen::extract_img_trigger(&req.content);
            if triggered {
                auto_image = true;
                req.content = if cleaned.trim().is_empty() {
                    "Descreva a cena atual.".to_owned()
                } else {
                    cleaned
                };
            }
        }
        let preset_id = req
            .preset_id
            .as_deref()
            .or_else(|| conv["presetId"].as_str());
        let limit = rules::user_limit_for(preset_id);
        if matches!(req.mode, TurnMode::Send | TurnMode::Edit)
            && rules::utf16_len(&req.content) > limit
        {
            if preset_id == Some("muse-spark-13") || preset_id.map_or(false, |p| p.starts_with("muse")) {
                let byte_limit = rules::byte_at(&req.content, limit);
                req.content.truncate(byte_limit);
            } else {
                return Err(Error::new(
                    422,
                    "Sua mensagem pode ter no máximo 6.000 caracteres.",
                ));
            }
        }
        let mode = match req.mode {
            TurnMode::Send => "send",
            TurnMode::Edit => "edit",
            TurnMode::Continue => "continue",
            TurnMode::Regenerate => "regenerate",
        }
        .to_string();
        // only the pairs the history ladder can use (30 by default), not the maximum of 50
        let mut input = json!({"convId":req.conv_id,"maxPairs":context::pairs_to_load(&conv)});
        match req.mode {
            TurnMode::Send => input["pendingUserText"] = json!(req.content.trim()),
            TurnMode::Edit => {
                input["interactionId"] = json!(req.target_id);
                input["overrideUserText"] = json!(req.content.trim());
            }
            TurnMode::Regenerate => input["dropLastPart"] = json!(true),
            _ => {}
        }
        let data = self.store.call(Request::Context(input)).await?;
        if data["current"].is_null() {
            return Err(Error::new(400, "Nada para responder."));
        }
        let validation = self.validation().await;
        let mut conv_for_plan = conv.clone();
        if let Some(providers) = &provider_snapshot {
            let available_ids = providers.model_ids();
            if let Some(resolved) = presets::resolve_available_route(
                &s(&conv, "presetId"),
                &s(&conv, "routeId"),
                &available_ids,
            ) {
                conv_for_plan["routeId"] = json!(resolved);
            }
        }
        let mut plan = presets::request(&conv_for_plan, vec![], &validation);
        let requested_route = s(&conv, "routeId");
        let is_antigravity = crate::antigravity::is_antigravity_route(&requested_route)
            || matches!(
                s(&conv, "presetId").as_str(),
                "gemini-helium" | "gemini-neon" | "gemini-hydrogen"
            );
        let backend = if self.config.is_android() && requested_route == "mobile-local" {
            crate::providers::SelectedBackend::Local
        } else if !self.config.is_android() && is_antigravity {
            if !self.antigravity.is_available() {
                return Err(Error::new(
                    503,
                    "Antigravity CLI (agy) indisponível neste PC.",
                )
                .extra("code", "PROVIDER_UNAVAILABLE"));
            }
            crate::providers::SelectedBackend::Antigravity {
                model: crate::antigravity::strip_model_prefix(&requested_route),
            }
        } else if let Some(providers) = &provider_snapshot {
            self.providers
                .select(
                    providers,
                    if self.config.is_android() {
                        &requested_route
                    } else {
                        plan.body["model"].as_str().unwrap_or_default()
                    },
                )
                .await
        } else if !self.config.is_android() {
            return Err(Error::new(
                503,
                "Geração experimental desabilitada; habilite apenas um upstream explícito.",
            ));
        } else {
            crate::providers::SelectedBackend::Local
        };
        if matches!(backend, crate::providers::SelectedBackend::Local) && !self.config.is_android()
        {
            return Err(Error::new(503, "Destino de fallback indisponível."));
        }
        if self.config.is_android() && requested_route != "mobile-local"
            && matches!(backend, crate::providers::SelectedBackend::Local)
        {
            return Err(Error::new(409,
                "Este modelo não está configurado no Android. Conecte ao PC para usar o modelo escolhido ou selecione explicitamente o modelo local nas opções do chat.")
                .extra("code", "REMOTE_MODEL_UNAVAILABLE"));
        }
        if self.config.is_android() {
            match &backend {
                crate::providers::SelectedBackend::Local => {
                    plan = presets::mobile_local_plan(&conv, &data["globalSettings"])
                }
                crate::providers::SelectedBackend::Cloud { provider, .. } => {
                    provider.prepare_mobile_plan(&mut plan)
                }
                crate::providers::SelectedBackend::Antigravity { .. } => {}
            }
        }
        if !presets::unrestricted_safety_enabled(&conv) {
            plan.controls["unrestrictedSafety"] = json!(false);
        }
        if let Some(obj) = plan.body.as_object_mut() {
            obj.remove("safetySettings");
            obj.remove("safety_settings");
            obj.remove("unrestrictedSafety");
        }
        let length = presets::apply_length(&mut plan, &data["globalSettings"]);
        let calibration = self
            .store
            .call(Request::Calibration(s(&conv, "routeId")))
            .await?["ratio"]
            .as_f64();
        let mut ctx = context::assemble(&data, &json!({}), &mode, &plan, calibration)?;
        if self.config.is_android() {
            ctx.report["routing"] = backend.diagnostic(&requested_route);
        }
        // hard cut of the generated text: the chosen size, or 135% of it in "approximate target" mode
        let bot_limit = rules::reply_bounds(&data["globalSettings"]).2;
        req.route_id = Some(s(&conv, "routeId"));
        req.preset_id = Some(s(&conv, "presetId"));
        req.effort = conv["effort"].as_str().map(str::to_owned);
        req.request = json!({"controls":plan.controls,"capacity":plan.capacity,"length":length,"presetVersion":presets::PRESET_VERSION,"systemMode":plan.system_mode});
        if *self.shutting_down.borrow() {
            return Err(Error::new(503, "Servidor em encerramento."));
        }
        if self
            .is_op_cancelled(&req.conv_id, req.op_id.as_deref())
            .await
        {
            return Err(Error::new(499, "Geração cancelada.").extra("code", "GENERATION_CANCELLED"));
        }
        let begin = self.store.call(Request::BeginTurn(req)).await?;
        // No SetContext here: `run` always stores the (possibly enriched) report moments later, and nothing reads
        // `context_json` back (it is diagnostic only), so a crash in between loses nothing recoverable.
        let report = public_report(&ctx.report);
        let (wake, _) = broadcast::channel(32);
        let (cancel, _cancel_keepalive) = watch::channel(false);
        let ack = json!({"opId":begin["opId"],"generationId":begin["generationId"],"mode":mode,"interactionId":begin["interactionId"],"partId":begin["partId"],"userMessage":begin["userMessage"],"revision":begin["revision"],
            "preset":{"id":conv["presetId"],"label":presets::by_id(&s(&conv,"presetId"))["label"],"routeId":conv["routeId"],"effort":conv["effort"]},"controls":plan.controls,"capacity":plan.capacity,"context":report,"length":length});
        let g = Arc::new(Generation {
            id: s(&begin, "generationId"),
            conv: s(&conv, "id"),
            version: s(&begin, "versionId"),
            part: s(&begin, "partId"),
            interaction: s(&begin, "interactionId"),
            mode,
            ack,
            output: Mutex::new(Output::new(String::new(), report, None)),
            wake,
            cancel,
            _cancel_keepalive,
            shutdown: self.shutting_down.subscribe(),
            ended: Notify::new(),
            created: Instant::now(),
            bot_limit,
        });
        {
            let mut active = self.active.lock().await;
            if *self.shutting_down.borrow() {
                return Err(Error::new(503, "Servidor em encerramento."));
            }
            active.insert(g.conv.clone(), g.clone());
        }
        let _=self.events.send(json!({"convId":g.conv,"type":"generation","generating":true,"revision":begin["revision"]}));
        plan.body["messages"] = Value::Array(std::mem::take(&mut ctx.messages));
        let this = self.clone();
        let task = g.clone();
        tokio::spawn(async move {
            this.run(task, data, plan, calibration, ctx, permit, backend, auto_image)
                .await;
        });
        Ok((g, false))
    }
    async fn run(
        &self,
        g: Arc<Generation>,
        mut data: Value,
        mut plan: presets::Plan,
        calibration: Option<f64>,
        mut ctx: context::Context,
        _permit: OwnedSemaphorePermit,
        backend: crate::providers::SelectedBackend,
        auto_image: bool,
    ) {
        let query = s(&data["current"], "userText");
        let persona = data["conv"]["persona"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Alex");
        let pairs_slice = data["pairs"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let scene_res = context::resolve_scene_presence(&data["scene"], &query, pairs_slice, persona);
        let persona_key = rules::key(persona);
        let scene_entities: Vec<String> = scene_res
            .effective_present
            .iter()
            .map(|name| rules::key(name))
            .filter(|k| !k.is_empty() && *k != persona_key)
            .collect();
        // When the user sends a short reaction ("Olho para ela. 'Tem certeza?'"),
        // enrich ONLY the semantic embedding input with the tail of the previous assistant turn
        // while keeping `queryText` clean for lexical and rare-anchor matching.
        let embed_query = if query.chars().count() < 180 {
            if let Some(prev_asst) = pairs_slice
                .last()
                .and_then(|p| p["assistant"].as_str())
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                let total_chars = prev_asst.chars().count();
                let tail: String = if total_chars > 320 {
                    prev_asst.chars().skip(total_chars - 320).collect()
                } else {
                    prev_asst.to_owned()
                };
                format!("{tail}\n{query}")
            } else {
                query.clone()
            }
        } else {
            query.clone()
        };
        let (vector, emb_model) = if !matches!(backend, crate::providers::SelectedBackend::Local)
            && self.local.embed_available()
        {
            let emb_fut = async {
                let fp = self.local.fingerprint().await;
                let vec = self.local.embed_text(&embed_query, true).await.ok();
                (vec, fp)
            };
            tokio::select! {
                biased;
                _ = g.cancelled() => (None, String::new()),
                res = tokio::time::timeout(Duration::from_secs(6), emb_fut) => {
                    match res {
                        Ok((vec, fp)) => (vec, fp),
                        Err(_) => (None, self.local.fast_fingerprint()),
                    }
                }
            }
        } else {
            (None, self.local.fast_fingerprint())
        };
        let initial_window_start = pairs_slice
            .get(pairs_slice.len().saturating_sub(ctx.selected_history_len))
            .map(|p| crate::n(p, "seq"))
            .unwrap_or_else(|| crate::n(&data["current"], "seq"));
        let window_start =
            context::retrieval_window_start_for_plan(&data, &plan).max(initial_window_start);
        let enriched = if g.is_cancelled() {
            None
        } else {
            let retrieve_fut = async {
                let retrieval = self
                    .store
                    .call(Request::Retrieve(json!({
                        "convId": g.conv,
                        "queryText": query,
                        "queryVec": vector,
                        "embeddingModel": emb_model,
                        "sceneEntities": scene_entities,
                        "beforeSeq": data["beforeSeq"],
                        "windowStartSeq": window_start,
                        "limit": 24
                    })))
                    .await?;
                context::assemble(&data, &retrieval, &g.mode, &plan, calibration)
            };
            tokio::select! {
                biased;
                _ = g.cancelled() => None,
                v = tokio::time::timeout(Duration::from_secs(12), retrieve_fut) => Some(v),
            }
        };
        if let Some(Ok(Ok(full))) = enriched {
            ctx = full;
            plan.body["messages"] = Value::Array(std::mem::take(&mut ctx.messages));
        }
        let conv = data["conv"].take();
        let global_settings = data["globalSettings"].take();
        drop(data);
        drop(query);
        if self.config.is_android() {
            ctx.report["routing"] = backend.diagnostic(&s(&conv, "routeId"));
        }
        let report = public_report(&ctx.report);
        let _ = self
            .store
            .call(Request::SetContext {
                generation_id: g.id.clone(),
                value: report.clone(),
            })
            .await;
        // Consumers already got the first report in the ack: only a different one is published.
        let changed = {
            let mut output = g.output.lock().await;
            let changed = output.context != report;
            if changed {
                output.set_context(report);
            }
            changed
        };
        if changed {
            let _ = g.wake.send(());
        }
        let (
            mut filter,
            mut finish,
            mut measured,
            mut error,
            mut saw_done,
            mut capped,
            mut reasoning,
        ) = (
            rules::ThinkFilter::default(),
            None,
            Value::Null,
            None,
            false,
            false,
            0usize,
        );
        let since = crate::now();
        // This guard survives the SSE consumer and style repair. Standby waits for its Drop.
        let session = if matches!(backend, crate::providers::SelectedBackend::Local) {
            Some(
                tokio::select! {
                    biased;
                    _ = g.cancelled() => Err(Error::new(503, "Geração cancelada.")),
                    session = self.local.chat_session() => session,
                },
            )
        } else {
            None
        };
        let mut error_code = Value::Null;
        let consume = async {
            if let crate::providers::SelectedBackend::Antigravity { model } = &backend {
                let messages = plan.body["messages"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let thinking_enabled = plan.controls["thinkingEnabled"] != false;
                let effort = plan.controls["requestedEffort"].as_str().map(str::to_owned);
                let (cancel_tx, cancel_rx) = watch::channel(g.is_cancelled());
                let g_cancel = g.clone();
                let cancel_bridge = tokio::spawn(async move {
                    g_cancel.cancelled().await;
                    let _ = cancel_tx.send(true);
                });
                let g_checkpoint = g.clone();
                let store_checkpoint = self.store.clone();
                let checkpoint_task = tokio::spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(2));
                    interval.tick().await;
                    let mut flushed = 0usize;
                    loop {
                        interval.tick().await;
                        if g_checkpoint.is_cancelled() {
                            break;
                        }
                        let grown = {
                            let output = g_checkpoint.output.lock().await;
                            (output.units != flushed).then(|| (output.units, output.buffer.clone()))
                        };
                        if let Some((units, text)) = grown
                            && store_checkpoint
                                .call(Request::FlushVersion {
                                    version_id: g_checkpoint.version.clone(),
                                    text,
                                })
                                .await
                                .is_ok()
                        {
                            flushed = units;
                        }
                    }
                });
                let turn_res = self
                    .antigravity
                    .stream_turn(
                        model,
                        &messages,
                        thinking_enabled,
                        effort.as_deref(),
                        crate::antigravity::TurnSessionContext {
                            conv_id: Some(g.conv.clone()),
                            mode: Some(g.mode.clone()),
                        },
                        cancel_rx,
                        |chunk| {
                            let visible = filter.push(&chunk);
                            let g_ref = g.clone();
                            let mgr = self.clone();
                            async move { mgr.delta(&g_ref, &visible).await }
                        },
                    )
                    .await;
                cancel_bridge.abort();
                checkpoint_task.abort();
                let turn = turn_res?;
                reasoning = reasoning.saturating_add(turn.reasoning_chars);
                if !turn.usage.is_null() {
                    measured = turn.usage;
                }
                if turn.capped {
                    capped = true;
                }
                finish = turn.finish_reason.or_else(|| Some("stop".to_owned()));
                saw_done = !turn.cancelled;
                return Ok(());
            }
            let current_model = match &backend {
                crate::providers::SelectedBackend::Cloud { model, .. } => model.clone(),
                _ => String::new(),
            };
            let mut retries = 0usize;
            let mut colab_tunnel_retries = 0usize;
            let (response, _stream_permit) = loop {
                if g.is_cancelled() {
                    return Ok(());
                }
                let attempt_permit = match &backend {
                    crate::providers::SelectedBackend::Cloud { provider, .. } => {
                        self.providers
                            .acquire_outbound(provider, Duration::from_secs(900))
                            .await?
                    }
                    crate::providers::SelectedBackend::Local
                    | crate::providers::SelectedBackend::Antigravity { .. } => None,
                };
                if g.is_cancelled() {
                    return Ok(());
                }
                let resp = match &backend {
                    crate::providers::SelectedBackend::Local => match session.as_ref().unwrap() {
                        Ok(session) => session.send(&plan.body, Duration::from_secs(900)).await?,
                        Err(e) => return Err(e.clone()),
                    },
                    crate::providers::SelectedBackend::Antigravity { .. } => unreachable!(),
                    crate::providers::SelectedBackend::Cloud { provider, .. } => {
                        provider
                            .chat_request(&self.client, &current_model, &plan.body, Duration::from_secs(900))
                            .send()
                            .await
                            .map_err(|err| {
                                if provider.id == crate::providers::REMOTE_LLM_PROVIDER_ID {
                                    if err.is_timeout() {
                                        Error::new(
                                            504,
                                            "Tempo limite esgotado ao aguardar o Colab (GPU pode estar carregando o modelo ou o túnel expirou).",
                                        )
                                        .extra("code", "UPSTREAM_TIMEOUT")
                                    } else {
                                        Error::new(
                                            502,
                                            "Não foi possível conectar ao Colab (GPU ou túnel Cloudflare pode estar offline ou expirado).",
                                        )
                                        .extra("code", "PROVIDER_UNAVAILABLE")
                                    }
                                } else {
                                    Error::new(
                                        502,
                                        "Requisição ao provedor falhou; nenhum destino alternativo foi enviado.",
                                    )
                                    .extra("code", "PROVIDER_UNAVAILABLE")
                                }
                            })?
                    }
                };
                if resp.status().is_success() {
                    break (resp, attempt_permit);
                }
                let status = resp.status();
                let body_text = resp.text().await.unwrap_or_default();
                drop(attempt_permit);
                warn!(generation = %g.id, http = status.as_u16(), body = %body_text, "provedor respondeu com erro");

                let is_token_limit = classify_token_limit(status, &body_text);

                if is_token_limit && retries < 2 {
                    retries += 1;
                    let current_max = plan.body["max_tokens"].as_u64().unwrap_or(2048);
                    let reduced_max = current_max > 2048;
                    if reduced_max {
                        plan.body["max_tokens"] = json!(2048);
                    }
                    let pruned = if let Some(msgs) = plan.body["messages"].as_array_mut() {
                        let start = if msgs.first().map_or(false, |m| m["role"] == "system") {
                            1
                        } else if msgs.len() >= 2
                            && msgs[0]["role"] == "user"
                            && msgs[1]["role"] == "assistant"
                        {
                            2
                        } else {
                            1
                        };
                        let end = msgs.len().saturating_sub(1);
                        if end > start {
                            let history_len = end - start;
                            let prune_count = (history_len / 2).max(1);
                            msgs.drain(start..start + prune_count);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    if reduced_max || pruned {
                        warn!(generation = %g.id, retries, "limite de tokens excedido; compactando prompt e tentando novamente");
                        continue;
                    }
                }

                let detail = serde_json::from_str::<Value>(&body_text)
                    .ok()
                    .and_then(|v| {
                        v["error"]["message"].as_str()
                            .or_else(|| v["error"].as_str())
                            .or_else(|| v["message"].as_str())
                            .or_else(|| v["msg"].as_str())
                            .or_else(|| v["displayTips"]["en"].as_str())
                            .map(str::to_owned)
                    });
                let provider_name = match &backend {
                    crate::providers::SelectedBackend::Cloud { provider, .. } =>
                        provider.id.as_str(),
                    _ => "mobile-local",
                };
                if provider_name == crate::providers::REMOTE_LLM_PROVIDER_ID
                    && matches!(status.as_u16(), 502 | 503 | 530)
                    && colab_tunnel_retries < 1
                    && !g.is_cancelled()
                {
                    colab_tunnel_retries += 1;
                    warn!(generation = %g.id, http = status.as_u16(), "túnel do Colab retornou erro transitório; tentando novamente em 1s");
                    tokio::select! {
                        biased;
                        _ = g.cancelled() => return Ok(()),
                        _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                    }
                    continue;
                }
                if provider_name == crate::providers::REMOTE_LLM_PROVIDER_ID {
                    match status.as_u16() {
                        504 => {
                            let err_msg = match detail {
                                Some(msg) => format!("Colab excedeu o tempo limite (HTTP 504): {msg}. A GPU ou o túnel pode estar offline ou expirado."),
                                None => "Colab excedeu o tempo limite (HTTP 504). A GPU ou o túnel pode estar offline ou expirado.".into(),
                            };
                            return Err(Error::new(504, err_msg)
                                .extra("code", "UPSTREAM_TIMEOUT")
                                .extra("body", json!(body_text)));
                        }
                        502 | 503 | 530 => {
                            let err_msg = match detail {
                                Some(msg) => format!("Colab indisponível (HTTP {status}): {msg}. A GPU ou o túnel Cloudflare pode estar offline ou expirado."),
                                None => format!("Colab indisponível (HTTP {status}). A GPU ou o túnel Cloudflare pode estar offline ou expirado."),
                            };
                            return Err(Error::new(502, err_msg)
                                .extra("code", "PROVIDER_UNAVAILABLE")
                                .extra("body", json!(body_text)));
                        }
                        _ => {}
                    }
                }
                let err_msg = match detail {
                    Some(msg) => format!("Provedor {provider_name} HTTP {status}: {msg}"),
                    None => format!("Provedor {provider_name} HTTP {status}"),
                };
                return Err(Error::new(502, err_msg).extra("body", json!(body_text)));
            };
            let mut stream = response.bytes_stream();
            let mut buffer = Vec::<u8>::new();
            let mut event = String::new();
            let mut checkpoint = tokio::time::interval(Duration::from_secs(2));
            checkpoint.tick().await;
            // UTF-16 length of the text at the last checkpoint: a tick without new text neither clones nor stores it
            let mut flushed = 0usize;
            let mut idle_deadline = tokio::time::Instant::now() + Duration::from_secs(180);
            loop {
                let chunk = tokio::select! {
                    biased;
                    _=g.cancelled()=>break,
                    _=checkpoint.tick()=>{
                        let grown = {
                            let output = g.output.lock().await;
                            (output.units != flushed).then(|| (output.units, output.buffer.clone()))
                        };
                        // The checkpoint is only a crash safeguard: the final FinishGeneration carries the whole text.
                        // A transient store error here used to abort the stream and truncate the reply as `error`;
                        // now it is skipped and the next tick tries again.
                        if let Some((units, text)) = grown
                            && self.store.call(Request::FlushVersion{version_id:g.version.clone(),text}).await.is_ok()
                        {
                            flushed = units;
                        }
                        continue;
                    },
                    _=tokio::time::sleep_until(idle_deadline)=>return Err(Error::new(504,"O provedor ficou sem responder.")),
                    value=stream.next()=>value,
                };
                let Some(chunk) = chunk else {
                    break;
                };
                let chunk = chunk.map_err(|_| Error::new(502, "Fluxo do provedor interrompido."))?;
                idle_deadline = tokio::time::Instant::now() + Duration::from_secs(180);
                buffer.extend_from_slice(&chunk);
                // Every individual event/line is bounded, including hidden reasoning.
                while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                    if end > 256 * 1024 {
                        return Err(Error::new(502, "Linha SSE excedeu o limite."));
                    }
                    let line = String::from_utf8(buffer.drain(..=end).collect())
                        .map_err(|_| Error::new(502, "UTF-8 upstream inválido."))?;
                    let line = line.trim_end_matches(['\n', '\r']);
                    if let Some(payload) = line.strip_prefix("data:") {
                        if !event.is_empty() {
                            event.push('\n');
                        }
                        event.push_str(payload.trim_start());
                        if event.len() > 256 * 1024 {
                            return Err(Error::new(502, "Evento SSE excedeu o limite."));
                        }
                    }
                    if !line.is_empty() {
                        continue;
                    }
                    if event.is_empty() {
                        continue;
                    }
                    let payload = std::mem::take(&mut event);
                    if payload == "[DONE]" {
                        saw_done = true;
                        continue;
                    }
                    let value: Value = serde_json::from_str(&payload)
                        .map_err(|_| Error::new(502, "JSON SSE upstream inválido."))?;
                    if !value["error"].is_null() {
                        return Err(Error::new(502, "Erro no fluxo do provedor."));
                    }
                    if !value["usage"].is_null() {
                        measured = value["usage"].clone();
                    }
                    let choice = &value["choices"][0];
                    let d = &choice["delta"];
                    for field in ["reasoning_content", "reasoning", "thinking"] {
                        if let Some(text) = d[field].as_str() {
                            reasoning = reasoning.saturating_add(rules::utf16_len(text));
                            break;
                        }
                    }
                    if let Some(text) = d["content"].as_str() {
                        let visible = filter.push(text);
                        if self.delta(&g, &visible).await {
                            capped = true;
                            break;
                        }
                    }
                    if let Some(reason) = choice["finish_reason"].as_str() {
                        finish = Some(reason.to_owned());
                    }
                }
                if buffer.len() > 256 * 1024 {
                    return Err(Error::new(502, "Linha SSE excedeu o limite."));
                }
                if capped {
                    break;
                }
            }
            Ok::<(), Error>(())
        };
        let is_antigravity_backend =
            matches!(backend, crate::providers::SelectedBackend::Antigravity { .. });
        let result = if g.is_cancelled() {
            drop(consume);
            Ok(())
        } else if is_antigravity_backend {
            // Let Antigravity stream_turn observe cancel_rx so it sends session/cancel and
            // clears stale ACP session state; enforce a 2s safety deadline after cancel.
            tokio::select! {
                biased;
                v = consume => v,
                _ = async {
                    g.cancelled().await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                } => Ok(()),
            }
        } else {
            tokio::select! {
                biased;
                _ = g.cancelled() => Ok(()),
                v = consume => v,
            }
        };
        if let Err(e) = result {
            warn!(generation = %g.id, code = e.status, "geração falhou no provedor");
            error_code = e.extra["code"].clone();
            error = Some(e.message);
        }
        if self.delta(&g, &filter.flush()).await {
            capped = true;
        }
        let mut stopped = g.is_cancelled();
        let mut status = if stopped {
            "interrupted"
        } else if capped
            || finish.as_deref() == Some("length")
            || finish.as_deref() == Some("max_tokens")
        {
            "length"
        } else if error.is_some() {
            "error"
        } else if finish.is_some() || saw_done {
            "complete"
        } else {
            "interrupted"
        };
        let raw_visible = g.output.lock().await.buffer.clone();
        let mut visible = raw_visible.clone();
        // A reply that ran into the hard cut ends at its last complete sentence instead of mid-word.
        if (capped
            || finish.as_deref() == Some("length")
            || finish.as_deref() == Some("max_tokens"))
            && !stopped
        {
            let trimmed = rules::trim_to_sentence(&visible);
            if trimmed.len() < visible.len() {
                visible = trimmed.to_owned();
                g.output.lock().await.replace(visible.clone());
            }
        }
        stopped = g.is_cancelled();
        if stopped {
            status = "interrupted";
        }
        let size = rules::reply_size(&global_settings);
        if visible.trim().is_empty() && error.is_none() && !stopped {
            error = Some("O modelo retornou uma resposta vazia.".into());
        }
        let pct = global_settings["dialoguePct"]
            .as_f64()
            .unwrap_or(65.0);
        let (before, mut style_report) = if stopped {
            (Value::Null, json!({"attempted":false}))
        } else {
            let b = style_policy::assess_settings(&visible, size, pct, &global_settings);
            let r = json!({"attempted":false,"before":b,"after":b});
            (b, r)
        };
        let server_capped = capped && !matches!(finish.as_deref(), Some("length" | "max_tokens"));
        let needs_style_repair =
            if matches!(backend, crate::providers::SelectedBackend::Antigravity { .. }) {
                let extreme_ratio_miss = (pct == 0.0 || pct == 100.0) && before["ratioOk"] != true;
                server_capped
                    || before["languageOk"] != true
                    || extreme_ratio_miss
            } else {
                before["ok"] != true || server_capped
            };
        if !visible.trim().is_empty()
            && !stopped
            && error.is_none()
            // a reply cut by the upstream limit is never rewritten: continuing it completes it;
            // a reply cut locally at bot_limit without upstream length exhaustion is analyzed and edited to fit the user's margin
            && (status == "complete" || server_capped)
            && needs_style_repair
        {
            let repair_body = if server_capped {
                let raw_before =
                    style_policy::assess_settings(&raw_visible, size, pct, &global_settings);
                let persona = conv["persona"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Alex");
                let instr = style_policy::ceiling_edit_instruction(
                    &raw_before,
                    g.bot_limit,
                    pct,
                    &global_settings,
                );
                style_report["reason"] = json!("ceiling_cap");
                style_report["rawCharacters"] = raw_before["characters"].clone();
                style_policy::ceiling_edit_body(&plan.body, &raw_visible, persona, &instr)
            } else {
                style_policy::repair_body(
                    &plan.body,
                    &visible,
                    &style_policy::instruction_settings(&before, pct, &global_settings),
                )
            };
            style_report["inputEstimate"] = json!(rules::estimate_messages(repair_body["messages"].as_array().unwrap()));
            let repair = async {
                if g.is_cancelled() {
                    return Ok(None);
                }
                if let crate::providers::SelectedBackend::Antigravity { model } = &backend {
                    let repair_messages = repair_body["messages"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    let (cancel_tx, cancel_rx) = watch::channel(g.is_cancelled());
                    let g_cancel = g.clone();
                    let cancel_bridge = tokio::spawn(async move {
                        g_cancel.cancelled().await;
                        let _ = cancel_tx.send(true);
                    });
                    let turn = self
                        .antigravity
                        .complete_text_with_context(
                            model,
                            &repair_messages,
                            false,
                            None,
                            crate::antigravity::TurnSessionContext {
                                conv_id: None,
                                mode: Some("repair".into()),
                            },
                            cancel_rx,
                        )
                        .await;
                    cancel_bridge.abort();
                    let turn = turn?;
                    return Ok(Some(json!({
                        "choices": [{
                            "finish_reason": turn.finish_reason.unwrap_or_else(|| "stop".into()),
                            "message": { "content": turn.text }
                        }],
                        "usage": turn.usage
                    })));
                }
                let _repair_permit = match &backend {
                    crate::providers::SelectedBackend::Cloud { provider, .. } => {
                        self.providers
                            .acquire_outbound(provider, Duration::from_secs(180))
                            .await?
                    }
                    crate::providers::SelectedBackend::Local
                    | crate::providers::SelectedBackend::Antigravity { .. } => None,
                };
                if g.is_cancelled() {
                    return Ok(None);
                }
                let response = match &backend {
                    crate::providers::SelectedBackend::Local => match session.as_ref().unwrap() {
                        Ok(session) => session.send(&repair_body, Duration::from_secs(180)).await?,
                        Err(e) => return Err(e.clone()),
                    },
                    crate::providers::SelectedBackend::Antigravity { .. } => unreachable!(),
                    crate::providers::SelectedBackend::Cloud {
                        provider, model, ..
                    } => provider
                        .chat_request(&self.client, model, &repair_body, Duration::from_secs(180))
                        .send()
                        .await
                        .map_err(|_| Error::new(502, "Revisão de estilo indisponível."))?,
                };
                let response = response
                    .error_for_status()
                    .map_err(|_| Error::new(502, "Revisão de estilo recusada."))?;
                crate::bounded_http::json(response, crate::bounded_http::STYLE_LIMIT)
                    .await
                    .map(Some)
                    .map_err(|_| Error::new(502, "Revisão de estilo inválida."))
            };
            let repaired = if g.is_cancelled() {
                drop(repair);
                None
            } else {
                tokio::select! {
                    biased;
                    _ = g.cancelled() => None,
                    result = repair => Some(result),
                }
            };
            let repair_cancelled = g.is_cancelled() || matches!(repaired, None | Some(Ok(None)));
            if !repair_cancelled {
                style_report["attempted"] = json!(true);
                style_report["accepted"] = json!(false);
                if let Some(Ok(Some(result))) = repaired {
                    let raw = result["choices"][0]["message"]["content"]
                        .as_str()
                        .unwrap_or_default();
                    let mut filter = rules::ThinkFilter::default();
                    let candidate = (filter.push(raw) + &filter.flush()).trim().to_owned();
                    let after =
                        style_policy::assess_settings(&candidate, size, pct, &global_settings);
                    let accept = style_policy::accept_repair(
                        &before,
                        &after,
                        &candidate,
                        result["choices"][0]["finish_reason"].as_str(),
                        size,
                        pct,
                        &global_settings,
                        server_capped,
                    );
                    style_report["usage"] = result["usage"].clone();
                    if accept {
                        visible = candidate;
                        if matches!(backend, crate::providers::SelectedBackend::Antigravity { .. }) {
                            self.antigravity.record_accepted_repair(&g.conv, &visible);
                        }
                        g.output.lock().await.replace(visible.clone());
                        if server_capped {
                            status = "complete";
                        }
                        style_report["accepted"] = json!(true);
                        style_report["after"] = after;
                    } else {
                        // "after" stays the saved text; the rejected candidate is recorded separately.
                        style_report["candidate"] = after;
                    }
                } else if let Some(Err(err)) = repaired {
                    style_report["error"] = json!(clipped(&err.to_string()));
                }
            }
            stopped = g.is_cancelled();
            if stopped {
                status = "interrupted";
            }
        }
        let usage = json!({"input":measured["prompt_tokens"].as_u64().unwrap_or(ctx.report["tokens"]["total"].as_u64().unwrap_or(0)),"output":measured["completion_tokens"].as_u64().unwrap_or(rules::estimate(&visible) as u64),
            "method":{"input":if measured["prompt_tokens"].is_number(){"measured"}else{"estimated"},"output":if measured["completion_tokens"].is_number(){"measured"}else{"estimated"}},
            "visibleEstimate":rules::estimate(&visible),"finish":finish,"reasoningHidden":reasoning>0||filter.hidden>0,"style":style_report,"length":plan.controls["length"]});
        if !matches!(backend, crate::providers::SelectedBackend::Antigravity { .. })
            && let Some(input) = measured["prompt_tokens"].as_u64()
        {
            let _ = self
                .store
                .call(Request::RecordUsage {
                    route_id: s(&conv, "routeId"),
                    raw: ctx.raw_estimate,
                    measured: input as usize,
                })
                .await;
        }
        let finish = FinishRequest {
            generation_id: g.id.clone(),
            status: status.into(),
            text: Some(visible.clone()),
            usage: usage.clone(),
            error: error.clone(),
        };
        // Idempotent (a retry after an unseen success answers `already`).
        let finalized = self.store.call_retrying(|| Request::FinishGeneration(finish.clone())).await;
        let final_event = match finalized {
            Ok(fin) => {
                if self.config.review
                    && matches!(status, "complete" | "length" | "interrupted")
                    && !visible.trim().is_empty()
                {
                    let flags = review::heuristic(&visible, &s(&conv, "persona"));
                    if !flags.is_empty() {
                        let _=self.store.call(Request::AddFlags(json!({"convId":g.conv,"versionId":g.version,"flags":flags,"source":"heuristic"}))).await;
                    }
                }
                json!({"done":true,"status":fin["status"],"error":error,"code":error_code,"message":fin["message"],"revision":fin["revision"],"usage":usage})
            }
            Err(e) => {
                json!({"done":true,"status":"error","error":format!("Falha na persistência final; checkpoint preservado: {}",e.message)})
            }
        };
        // Metadata only: never the text, the prompt or the memories.
        info!(
            generation = %g.id,
            status = final_event["status"].as_str().unwrap_or("error"),
            ms = g.created.elapsed().as_millis() as u64,
            input = usage["input"].as_u64().unwrap_or(0),
            output = usage["output"].as_u64().unwrap_or(0),
            "geração encerrada"
        );
        self.active.lock().await.remove(&g.conv);
        // Release capacity before publishing done; its consumer may send immediately.
        drop(session);
        drop(_permit);
        g.output.lock().await.final_event = Some(final_event.clone());
        let _ = g.wake.send(());
        g.ended.notify_waiters();
        let _=self.events.send(json!({"convId":g.conv,"type":"message","revision":final_event["revision"],"generating":false}));
        self.jobs.notify_one();
        if auto_image
            && !self.config.is_android()
            && final_event["status"].as_str() == Some("complete")
            && !visible.trim().is_empty()
        {
            let img_svc = self.image_gen.clone();
            let events = self.events.clone();
            let conv_id = g.conv.clone();
            let part_id = g.part.clone();
            let scene_text = visible.clone();
            let chat_name = s(&conv, "name");
            tokio::spawn(async move {
                if let Err(err) = img_svc
                    .generate_for_message(&conv_id, &part_id, &scene_text, &chat_name, &events)
                    .await
                {
                    warn!(conv = %conv_id, part = %part_id, error = %err.message, "falha ao gerar imagem automática ({{IMG}})");
                }
            });
        }
        let request_log = match &backend {
            crate::providers::SelectedBackend::Cloud { provider, .. } => {
                provider.request_log.clone()
            }
            _ => None,
        };
        let last = if request_log.is_some() {
            plan.body["messages"]
                .as_array()
                .and_then(|m| m.iter().rev().find(|m| m["role"] == "user"))
                .map(|m| s(m, "content"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let (family, omit_off) = {
            let preset = presets::by_id(&s(&conv, "presetId"));
            (s(&preset, "family"), preset["thinkingOffShape"] == "omit")
        };
        let thinking_off = plan.controls["thinkingEnabled"] == false;
        let expected_effort = conv["effort"].clone();
        let generation_id = g.id.clone();
        // Read-only log retries need only this match key and these controls. Release
        // prompt/history/memory payloads and the task's output owner before waiting.
        drop(plan);
        drop(conv);
        drop(global_settings);
        drop(ctx);
        drop(visible);
        drop(measured);
        drop(style_report);
        drop(usage);
        drop(final_event);
        drop(filter);
        drop(backend);
        drop(g);
        if let Some(file) = request_log {
            let mut check = json!({"found":false,"verification":"unverified"});
            // The router writes/fills its log asynchronously. A missing/busy row
            // is provisional; bounded retries never write to or assume its DB.
            for delay in [0, 100, 400, 1500, 4000] {
                if delay > 0 {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                let (file, since, last, family) =
                    (file.clone(), since.clone(), last.clone(), family.clone());
                let evidence = tokio::task::spawn_blocking(move || {
                    crate::router_log::find(std::path::Path::new(&file), &since, &last, &family)
                })
                .await
                .unwrap_or(json!({"found":false,"reason":"leitor indisponível"}));
                if evidence["found"] == true {
                    check = evidence;
                    if check["usage"]["input"].as_u64().unwrap_or(0) > 0 {
                        break;
                    }
                } else if check["found"] != true {
                    check = evidence;
                }
            }
            let value = if check["found"] == true {
                let off_confirmed = matches!(
                    check["thinking"]["type"].as_str(),
                    Some("disabled" | "between_tools")
) || check["effort"] == "none"
                    // GLM 5.2 (cbai): thinking is only off WITHOUT any control in the request
                    || omit_off && check["thinking"].is_null() && check["effort"].is_null();
                let off_check = if off_confirmed {
                    json!(true)
                } else if !check["thinking"].is_null() || !check["effort"].is_null() {
                    json!(false)
                } else {
                    Value::Null
                };
                json!({"checkedAt":crate::now(),"provider":check["provider"],"model":check["model"],"effortExpected":expected_effort,"effortSent":check["effort"],"effortOk":if thinking_off {off_check.clone()}else{json!(expected_effort==check["effort"])},"thinkingEnabled":!thinking_off,"thinkingOk":if thinking_off {off_check}else{Value::Null},"thinkingMode":check["thinking"],"maxTokens":check["maxTokens"],"usage":check["usage"]})
            } else {
                json!({"checkedAt":crate::now(),"notFound":true,"verification":"unverified","reason":check["reason"]})
            };
            let _ = self
                .store
                .call(Request::ProviderCheck {
                    generation_id: generation_id.clone(),
                    value,
                })
                .await;
        } else if self.config.is_android() {
            let _ = self.store.call(Request::ProviderCheck { generation_id,
                value: json!({"verification":"unverified","availability":"not_available","effortOk":null,"thinkingOk":null,"reason":"requestLog não disponível no mobile"}) }).await;
        }
    }
    async fn delta(&self, g: &Generation, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let mut state = g.output.lock().await;
        let left = g.bot_limit.saturating_sub(state.units);
        let accepted = rules::clip(text, left);
        let capped =
            accepted.len() < text.len() || state.units + rules::utf16_len(accepted) >= g.bot_limit;
        state.append(accepted);
        drop(state);
        let _ = g.wake.send(());
        capped
    }
    pub async fn stop(&self, conv: &str, id: &str, op_id: Option<&str>) -> Result<Value> {
        if let Some(op) = op_id.map(str::trim).filter(|s| !s.is_empty()) {
            self.mark_op_cancelled(conv, op).await;
        }
        let g = if id == "active" {
            if let Some(g) = self.get(conv, None).await {
                g
            } else if let Some(op) = op_id.map(str::trim).filter(|s| !s.is_empty()) {
                let old = self
                    .store
                    .call(Request::GenerationByOp {
                        conv_id: conv.into(),
                        op_id: op.into(),
                    })
                    .await?;
                if let Some(gid) = old["generationId"].as_str().filter(|s| !s.is_empty()) {
                    if let Some(g) = self.get(conv, Some(gid)).await {
                        g
                    } else {
                        return Ok(json!({"ok":true,"already":true}));
                    }
                } else {
                    return Ok(json!({"ok":true,"already":true}));
                }
            } else {
                return Ok(json!({"ok":true,"already":true}));
            }
        } else if let Some(g) = self.get(conv, Some(id)).await {
            g
        } else {
            // A finalized generation is no longer retained by the supervisor. Stop
            // remains idempotent for persisted turns, as it was for the recent cache.
            self.persisted(conv, id).await.map_err(|e| {
                if e.status == 404 {
                    Error::new(404, "Nenhuma geração em andamento.")
                } else {
                    e
                }
            })?
        };
        let _ = g.cancel.send_replace(true);
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            let notified = g.ended.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if g.output.lock().await.final_event.is_some() {
                break;
            }
            if tokio::time::timeout_at(deadline.into(), notified.as_mut())
                .await
                .is_err()
            {
                return Err(Error::new(
                    504,
                    "Parada solicitada; finalização ainda pendente.",
                ));
            }
        }
        Ok(json!({"ok":true}))
    }
    pub async fn shutdown(&self) {
        let _ = self.shutting_down.send_replace(true);
        let _start_guard = self.start_gate.lock().await;
        let jobs = self
            .active
            .lock()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for g in &jobs {
            let _ = g.cancel.send_replace(true);
        }
        drop(_start_guard);
        for g in jobs {
            let _ = self.stop(&g.conv, &g.id, None).await;
        }
    }
    pub async fn persisted(&self, conv: &str, id: &str) -> Result<Arc<Generation>> {
        let old = self.store.call(Request::GetGeneration(id.into())).await?;
        if old.is_null() || old["convId"] != conv {
            return Err(Error::new(404, "Geração não encontrada."));
        }
        let (wake, _) = broadcast::channel(32);
        let (cancel, _cancel_keepalive) = watch::channel(false);
        Ok(Arc::new(Generation {
            id: id.into(),
            conv: conv.into(),
            version: s(&old, "versionId"),
            part: s(&old, "partId"),
            interaction: s(&old, "interactionId"),
            mode: s(&old, "mode"),
            ack: replay_ack(&old),
            output: Mutex::new(Output::new(
                s(&old, "content"),
                old["context"].clone(),
                Some(json!({"done":true,"status":old["status"],"replay":true})),
            )),
            wake,
            cancel,
            _cancel_keepalive,
            shutdown: self.shutting_down.subscribe(),
            ended: Notify::new(),
            created: Instant::now(),
            bot_limit: rules::REPLY_STORE_LIMIT,
        }))
    }
    pub async fn stream(
        &self,
        g: Arc<Generation>,
        from: usize,
        replay: bool,
    ) -> Result<
        axum::response::sse::Sse<
            impl futures_util::Stream<
                Item = std::result::Result<axum::response::sse::Event, std::convert::Infallible>,
            > + Send
            + 'static,
        >,
    > {
        let cursor = {
            let state = g.output.lock().await;
            let Some(rest) = rules::suffix(&state.buffer, from) else {
                return Err(Error::new(400, "Offset UTF-16 inválido."));
            };
            Cursor {
                offset: from,
                byte: state.buffer.len() - rest.len(),
                epoch: state.epoch,
                context_rev: 0,
            }
        };
        let wake = g.wake.subscribe();
        let stream = futures_util::stream::unfold(
            (g, wake, cursor, true, false, Vec::<Value>::new()),
            move |(g, mut wake, mut cursor, mut ack, mut done, mut events)| async move {
                loop {
                    if !events.is_empty() {
                        let event = events.remove(0);
                        if event["done"] == true {
                            done = true;
                        }
                        return Some((
                            Ok(axum::response::sse::Event::default().data(event.to_string())),
                            (g, wake, cursor, ack, done, events),
                        ));
                    }
                    if done {
                        return None;
                    }
                    if !ack {
                        let _ = wake.recv().await;
                    }
                    events = g.snapshot(&mut cursor, ack).await;
                    if replay {
                        for event in &mut events {
                            if event["ack"].is_object() {
                                event["ack"]["replay"] = json!(true);
                            }
                            if event["done"] == true {
                                event["replay"] = json!(true);
                            }
                        }
                    }
                    ack = false;
                }
            },
        );
        Ok(axum::response::sse::Sse::new(stream)
            .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
    }
}
async fn read_validation(path: &std::path::Path) -> Option<Value> {
    use tokio::io::AsyncReadExt;
    const LIMIT: usize = 2 * 1024 * 1024;
    let mut file = tokio::fs::File::open(path).await.ok()?;
    if file.metadata().await.ok()?.len() >= LIMIT as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        // At the boundary, read at most one byte to detect a concurrently grown file.
        let left = LIMIT - bytes.len();
        let n = file.read(&mut chunk[..left.min(8192)]).await.ok()?;
        if n == 0 {
            return serde_json::from_slice(&bytes).ok();
        }
        let len = bytes.len().checked_add(n)?;
        if len >= LIMIT {
            return None;
        }
        if len > bytes.capacity() {
            let capacity = bytes.capacity().saturating_mul(2).max(len).min(LIMIT);
            bytes.reserve_exact(capacity - bytes.len());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
}

pub fn classify_token_limit(status: reqwest::StatusCode, body_text: &str) -> bool {
    if !matches!(status.as_u16(), 400 | 402 | 413 | 422) {
        return false;
    }
    let lower = body_text.to_lowercase();
    let has_excluded_token = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| matches!(w, "tpm" | "rpm" | "tpd" | "rpd"));
    let is_rate_or_auth_or_quota = has_excluded_token
        || [
            "rate limit",
            "rate_limit",
            "ratelimit",
            "too many requests",
            "too_many_requests",
            "tokens per min",
            "tokens_per_min",
            "tokens per sec",
            "requests per min",
            "per minute",
            "per second",
            "per hour",
            "per day",
            "quota",
            "insufficient_quota",
            "throttle",
            "throttled",
            "throttling",
            "unauthorized",
            "forbidden",
            "authentication",
            "invalid_api_key",
            "invalid api key",
            "invalid token",
            "token expired",
            "cooldown",
            "try again later",
            "retry after",
            "retry-after",
        ]
        .iter()
        .any(|kw| lower.contains(kw));
    if is_rate_or_auth_or_quota {
        return false;
    }
    if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
        return true;
    }
    lower.contains("context_length_exceeded")
        || lower.contains("context length")
        || lower.contains("context_length")
        || lower.contains("maximum context length")
        || lower.contains("prompt is too long")
        || lower.contains("prompt too long")
        || lower.contains("input is too long")
        || lower.contains("prompt tokens limit exceeded")
        || lower.contains("maximum number of tokens")
        || lower.contains("requires more credits")
        || lower.contains("fewer max_tokens")
        || lower.contains("too many tokens")
        || (lower.contains("input token count") && lower.contains("exceed"))
        || (lower.contains("max_tokens")
            && (lower.contains("exceed")
                || lower.contains("too large")
                || lower.contains("reduce")
                || lower.contains("fewer")))
}

pub async fn write_character(file: &std::path::Path, text: &str) -> Result<()> {
    tokio::fs::create_dir_all(file.parent().unwrap()).await?;
    let tmp = file.with_extension(format!("{}.tmp", crate::id()));
    tokio::fs::write(&tmp, text).await?;
    tokio::fs::rename(&tmp, file).await?;
    Ok(())
}
