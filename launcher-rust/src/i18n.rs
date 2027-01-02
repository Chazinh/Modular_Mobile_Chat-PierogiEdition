//! Multilingual support (English, Brazilian Portuguese, Traditional Chinese)
//! with Windows system locale auto-detection and fallback to English (`en`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "zh-TW")]
    ZhTw,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::PtBr, Lang::ZhTw];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::PtBr => "pt-BR",
            Lang::ZhTw => "zh-TW",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en-gb" => Some(Lang::En),
            "pt" | "pt-br" | "pt_br" => Some(Lang::PtBr),
            "zh" | "zh-tw" | "zh_tw" | "zh-hant" | "zh-hk" => Some(Lang::ZhTw),
            _ => None,
        }
    }
}

/// Maps any OS locale string (e.g. `pt-BR`, `zh-Hant-TW`, `en-US`, `ja-JP`) to our 3 supported languages.
/// Rules: `pt*` -> `pt-BR`, `zh*` -> `zh-TW`, `en*` -> `en`, anything else / empty -> `en`.
pub fn map_locale_to_lang(locale: Option<&str>) -> Lang {
    let Some(raw) = locale else {
        return Lang::En;
    };
    let norm = raw.trim().replace('_', "-").to_ascii_lowercase();
    if norm.is_empty() {
        return Lang::En;
    }
    let primary = norm.split('-').next().unwrap_or_default();
    match primary {
        "pt" => Lang::PtBr,
        "zh" => Lang::ZhTw,
        "en" => Lang::En,
        _ => Lang::En,
    }
}

/// Reads the current Windows user locale (`GetUserDefaultLocaleName`, falling back to `LANG` env).
pub fn detect_system_locale_raw() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        // SAFETY: `buf` has 85 UTF-16 code units (LOCALE_NAME_MAX_LENGTH) and is writable.
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len > 1 {
            let text = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.split('.').next().unwrap_or_default().trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

pub fn detect_default_lang() -> Lang {
    map_locale_to_lang(detect_system_locale_raw().as_deref())
}

pub fn dictionary(lang: Lang) -> BTreeMap<&'static str, &'static str> {
    match lang {
        Lang::En => dict_en(),
        Lang::PtBr => dict_pt_br(),
        Lang::ZhTw => dict_zh_tw(),
    }
}

pub fn all_dictionaries() -> BTreeMap<&'static str, BTreeMap<&'static str, &'static str>> {
    let mut map = BTreeMap::new();
    for lang in Lang::ALL {
        map.insert(lang.code(), dictionary(lang));
    }
    map
}

fn dict_en() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("app.title", "ModularChat 5.1.2 — Server Manager"),
        ("app.brand", "ModularChat 5.1.2"),
        ("app.subtitle", "Native Rust Server Manager"),
        ("header.terminal", "Terminal"),
        ("header.terminalTooltip", "Toggle live backend, build, and server console"),
        ("header.themeTooltip", "Switch between Dark and Light mode"),
        ("header.themeDark", "Dark"),
        ("header.themeLight", "Light"),
        ("header.iconTooltip", "Switch desktop app icon (Dark / Light Pierogi)"),
        ("header.iconDark", "Dark Icon"),
        ("header.iconLight", "Light Icon"),
        ("status.running", "Running"),
        ("status.starting", "Starting"),
        ("status.stopping", "Stopping"),
        ("status.building", "Building"),
        ("status.stopped", "Stopped"),
        ("status.error", "Error"),
        ("nav.overview", "Overview & Server"),
        ("nav.models", "Models & Providers"),
        ("nav.accounts", "Accounts & Pairing"),
        ("nav.settings", "Server Settings"),
        ("ctrl.start", "Start Server"),
        ("ctrl.stop", "Stop Server"),
        ("ctrl.restart", "Restart"),
        ("ctrl.openChat", "Open Chat UI"),
        ("ctrl.localUrl", "PC URL"),
        ("ctrl.lanUrl", "Mobile LAN URL"),
        ("ctrl.pairingCode", "Pairing Code"),
        ("ctrl.refreshCode", "New Code"),
        ("ctrl.copy", "Copy"),
        ("ctrl.copied", "Copied!"),
        ("overview.title", "Server Control & Overview"),
        ("overview.desc", "Start, monitor, pair mobile devices, and compile updates silently without external command prompts."),
        ("overview.serverCard", "Server Runtime"),
        ("overview.pid", "Process PID"),
        ("overview.uptime", "Mode"),
        ("overview.binary", "Server Executable"),
        ("overview.clientDist", "Web UI Bundle"),
        ("overview.dataDir", "Protected Data Directory"),
        ("overview.vaultSafe", "Encrypted vault, keys, providers, and backups are preserved safely and never overwritten."),
        ("overview.buildCard", "Build & Update (Background)"),
        ("overview.buildDesc", "Recompile the Rust server (auto-detecting MSVC) and web client silently in the background. Output streams live into the top-left Terminal drawer."),
        ("overview.buildBtn", "Compile / Update App"),
        ("overview.buildingBtn", "Compiling..."),
        ("overview.standaloneNote", "Running in standalone installed mode (pre-compiled binaries bundled)."),
        ("overview.pairingCard", "Quick Pairing"),
        ("overview.pairingHint", "Start the server to display the 6-digit pairing code and scannable LAN QR code."),
        ("overview.scanQr", "Scan with ModularChat or your phone camera to pair in one tap."),
        ("overview.zoomQr", "Zoom"),
        ("overview.pcName", "PC Name"),
        ("overview.macAddress", "MAC Address"),
        ("overview.otherIps", "Secondary adapters"),
        ("overview.openInExplorer", "Open in Explorer"),
        ("overview.showDetails", "Show details"),
        ("overview.hideDetails", "Hide details"),
        ("overview.buildOutputLabel", "Build Output Folder"),
        ("overview.buildOutputPlaceholder", "Default (repo dist-windows)"),
        ("overview.desktop", "Desktop"),
        ("overview.clear", "Clear"),
        ("overview.openFolder", "Open"),
        ("overview.startFirstForQr", "Start the server first to generate a pairing QR code."),
        ("models.title", "Models & Providers"),
        ("models.desc", "Configure your LAN/OpenAI router, Google Antigravity CLI, Colab Gemma 4, and optional local memory models directly."),
        ("models.lan.title", "LAN / OpenAI-Compatible Router"),
        ("models.lan.badge", "9Router / OpenRouter / Custom"),
        ("models.lan.desc", "Connect to 9Router, OpenRouter, or any OpenAI-compatible endpoint. Saved atomically into providers.json while preserving all other providers, aliases, and fallbacks."),
        ("models.lan.providerId", "Provider ID"),
        ("models.lan.baseUrl", "Base URL (/v1)"),
        ("models.lan.apiKey", "API Key (masked)"),
        ("models.lan.apiKeyPlaceholder", "Leave blank to keep existing key"),
        ("models.lan.apiKeySaved", "Saved key configured"),
        ("models.lan.reveal", "Show"),
        ("models.lan.hide", "Hide"),
        ("models.lan.clearKey", "Clear key"),
        ("models.lan.models", "Default Models (comma-separated, optional)"),
        ("models.lan.modelsHint", "Leave empty to auto-discover models from /v1/models."),
        ("models.lan.makeDefault", "Use as default provider"),
        ("models.lan.maxConcurrent", "Provider Max Concurrent"),
        ("models.lan.testBtn", "Test Connection & Fetch Models"),
        ("models.lan.saveBtn", "Save to providers.json"),
        ("models.lan.start9Router", "Start 9Router"),
        ("models.lan.nineRouterRunning", "9Router active"),
        ("models.lan.nineRouterStopped", "9Router offline"),
        ("models.lan.existingProviders", "Other saved providers in providers.json"),
        ("models.lan.httpNote", "Desktop security: use HTTPS for remote hosts, or HTTP on localhost / 127.0.0.1."),
        ("models.ag.title", "Antigravity CLI (Gemini)"),
        ("models.ag.badge", "Gemini Helium / Neon"),
        ("models.ag.desc", "Direct ACP integration with the official Antigravity CLI (agy.exe) using ModularChat's isolated profile."),
        ("models.ag.enable", "Enable Antigravity CLI backend"),
        ("models.ag.binary", "Detected CLI Binary"),
        ("models.ag.notFound", "Not found (install agy or set custom path)"),
        ("models.ag.authState", "Account Status"),
        ("models.ag.connected", "Connected"),
        ("models.ag.disconnected", "Disconnected"),
        ("models.ag.needsLogin", "Sign-in required"),
        ("models.ag.availableModels", "Available Routes"),
        ("models.ag.loginBtn", "Connect / Switch Account"),
        ("models.ag.logoutBtn", "Disconnect (ModularChat only)"),
        ("models.ag.testBtn", "Refresh & Check CLI"),
        ("models.ag.catalogTitle", "CLI Models in App (Compile & Runtime)"),
        ("models.ag.catalogDesc", "Detect models from the Antigravity CLI, pick efforts and deep thinking, and add them to the app with one click. Saved models apply to the server and are baked in when compiling."),
        ("models.ag.detectBtn", "Detect CLI Models"),
        ("models.ag.detectingBtn", "Detecting..."),
        ("models.ag.saveModelsBtn", "Save Models to App"),
        ("models.ag.addModel", "+ Add"),
        ("models.ag.removeModel", "Remove"),
        ("models.ag.inApp", "In app"),
        ("models.ag.fromCli", "Available in CLI"),
        ("models.ag.deepThinking", "Deep thinking"),
        ("models.ag.noEfforts", "No effort levels"),
        ("models.ag.modelsSaved", "CLI models saved and synced for compile."),
        ("models.img.title", "Scene Image Generator (1366×768)"),
        ("models.img.badge", "Modular · {IMG}"),
        ("models.img.desc", "Generate scene illustrations from any reply block or by including {IMG} in a sent message. Output is locked on the server to 1366×768 and indexed inside app storage."),
        ("models.img.enable", "Enable scene image generation"),
        ("models.img.provider", "Image Generator Backend"),
        ("models.img.providerAg", "Antigravity CLI (Nano Banana 3)"),
        ("models.img.providerOpenAi", "OpenAI-Compatible (/v1/images/generations)"),
        ("models.img.providerCustom", "Custom HTTP Endpoint"),
        ("models.img.baseUrl", "Endpoint URL"),
        ("models.img.model", "Image Model ID"),
        ("models.img.apiKey", "API Key (masked)"),
        ("models.img.stylePrompt", "Optional Style Prompt"),
        ("models.img.stylePlaceholder", "e.g. painterly anime, warm cinematic lighting"),
        ("models.img.lockedHint", "Server-locked resolution: 1366×768 (16:9) · Prompt trigger: {IMG}"),
        ("models.img.saveBtn", "Save Image Generator"),
        ("models.colab.title", "Gemma on Colab & Local Memory Models"),
        ("models.colab.badge", "Colab L4 + llama.cpp"),
        ("models.colab.desc", "Configure Gemma 4 31B hosted on Google Colab (saved to remote-llm.json) and optional local GGUF memory models."),
        ("models.colab.enable", "Enable Remote Colab LLM"),
        ("models.colab.baseUrl", "Colab Gateway URL (/v1)"),
        ("models.colab.apiKey", "Gateway API Key"),
        ("models.colab.model", "Model ID"),
        ("models.colab.testBtn", "Test Connection (/health)"),
        ("models.colab.saveBtn", "Save remote-llm.json"),
        ("models.colab.sessionActions", "Colab L4 Session Controls"),
        ("models.colab.statusBtn", "Check Colab Status"),
        ("models.colab.stopBtn", "Stop Colab GPU"),
        ("models.colab.switchBtn", "Switch Colab Account"),
        ("models.local.title", "Local Memory Models (llama.cpp, optional)"),
        ("models.local.enable", "Enable local memory models"),
        ("models.local.home", "Local Models Home (MC_LOCAL_HOME)"),
        ("models.local.server", "llama-server.exe (LLAMA_SERVER)"),
        ("models.local.chatModel", "Chat Memory GGUF (LOCAL_CHAT_MODEL)"),
        ("models.local.embedModel", "Embedding GGUF (LOCAL_EMBED_MODEL)"),
        ("models.local.idleMs", "Idle Unload Timeout (ms)"),
        ("models.local.saveBtn", "Save Local Model Paths"),
        ("accounts.title", "Accounts & Device Pairing"),
        ("accounts.desc", "Switch Google accounts cleanly without touching your encrypted chat vault or system-wide sessions."),
        ("accounts.agCard", "Antigravity CLI Google Account"),
        ("accounts.agNote", "Disconnecting only clears ModularChat's isolated profile marker; your PC's main Antigravity CLI session stays untouched."),
        ("accounts.colabCard", "Google Colab Account"),
        ("accounts.colabNote", "Use Colab CLI to check compute units or switch Google accounts for Gemma 4 31B sessions."),
        ("accounts.colabCli", "Colab CLI"),
        ("settings.title", "Server Configuration"),
        ("settings.desc", "Customize data directory, network binding, and token/context limits. Saved atomically to launcher-config.json."),
        ("settings.storageCard", "Data Directory & Safety"),
        ("settings.appearanceSaved", "Appearance updated."),
        ("settings.corePromptCard", "Core Prompt (Runtime Override)"),
        ("settings.corePromptDefaultBadge", "Built-in default"),
        ("settings.corePromptCustomBadge", "Custom (core-prompt.txt)"),
        ("settings.corePromptDesc", "Edits DATA_DIR/core-prompt.txt directly. Changes apply live on the next reply without restarting the server and stay strictly local (never bundled in releases or Git)."),
        ("settings.corePromptHint", "Keep placeholders such as {{persona}}, {{format_rules}}, {{dialogue}}, {{size_target}}, {{turn_control}} and {{content_block}} intact."),
        ("settings.corePromptSave", "Save Core Prompt"),
        ("settings.corePromptReset", "Restore Default"),
        ("settings.corePromptSaved", "Core prompt saved to DATA_DIR/core-prompt.txt."),
        ("settings.corePromptResetDone", "Built-in default core prompt restored."),
        ("settings.corePromptChars", "chars"),
        ("settings.dataDir", "Data Directory (DATA_DIR)"),
        ("settings.browse", "Browse..."),
        ("settings.dataWarn", "Safety Lock: Changing Data Directory points the server to that folder without copying, modifying, or deleting any existing personal files or vaults."),
        ("settings.networkCard", "Network & Security"),
        ("settings.host", "Bind Address (HOST)"),
        ("settings.hostLan", "0.0.0.0 (Allow Mobile LAN + PC)"),
        ("settings.hostLocal", "127.0.0.1 (This PC Only)"),
        ("settings.port", "Server Port (PORT)"),
        ("settings.requirePairing", "Require 6-digit device pairing"),
        ("settings.pairingLanHint", "Required automatically when listening on LAN (0.0.0.0)."),
        ("settings.auto9Router", "Auto-start 9Router with server"),
        ("settings.nineRouterPort", "9Router Port"),
        ("settings.tokensCard", "Token & Concurrency Limits"),
        ("settings.contextLimit", "Default Context Hard Limit (tokens)"),
        ("settings.contextHint", "Passed as MC_DEFAULT_CONTEXT_HARD_LIMIT when chats do not set a custom override."),
        ("settings.maxGenerations", "Max Parallel Generations"),
        ("settings.maxConcurrent", "Max Concurrent Upstream Requests"),
        ("settings.maxConcurrentHint", "0 = unlimited, 1–32 per normalized upstream base URL."),
        ("settings.saveBtn", "Save Server Settings"),
        ("settings.savedMsg", "Settings saved safely."),
        ("settings.restartHint", "Restart the server to apply updated environment variables."),
        ("terminal.title", "Live Console Output"),
        ("terminal.empty", "No console output yet. Start the server, run a build, or test a connection to view live logs."),
        ("terminal.clear", "Clear"),
        ("terminal.copy", "Copy"),
        ("terminal.autoScroll", "Auto-scroll"),
        ("terminal.close", "Close"),
        ("toast.saved", "Saved successfully"),
        ("toast.error", "Action failed"),
        ("toast.testOk", "Connection succeeded"),
        ("toast.testFail", "Connection failed"),
    ])
}

fn dict_pt_br() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("app.title", "ModularChat 5.1.2 — Gerenciador do Servidor"),
        ("app.brand", "ModularChat 5.1.2"),
        ("app.subtitle", "Gerenciador Nativo em Rust"),
        ("header.terminal", "Terminal"),
        ("header.terminalTooltip", "Mostrar ou ocultar logs ao vivo do servidor, compilação e conexões"),
        ("header.themeTooltip", "Alternar entre modo escuro e modo claro"),
        ("header.themeDark", "Escuro"),
        ("header.themeLight", "Claro"),
        ("header.iconTooltip", "Alternar ícone do programa no PC (Pierogi Escuro / Claro)"),
        ("header.iconDark", "Ícone Escuro"),
        ("header.iconLight", "Ícone Claro"),
        ("status.running", "Em execução"),
        ("status.starting", "Iniciando"),
        ("status.stopping", "Parando"),
        ("status.building", "Compilando"),
        ("status.stopped", "Parado"),
        ("status.error", "Erro"),
        ("nav.overview", "Visão Geral e Servidor"),
        ("nav.models", "Modelos e Provedores"),
        ("nav.accounts", "Contas e Pareamento"),
        ("nav.settings", "Configurações do Servidor"),
        ("ctrl.start", "Iniciar Servidor"),
        ("ctrl.stop", "Parar Servidor"),
        ("ctrl.restart", "Reiniciar"),
        ("ctrl.openChat", "Abrir Chat no Navegador"),
        ("ctrl.localUrl", "URL no PC"),
        ("ctrl.lanUrl", "URL LAN (Celular)"),
        ("ctrl.pairingCode", "Código de Pareamento"),
        ("ctrl.refreshCode", "Novo Código"),
        ("ctrl.copy", "Copiar"),
        ("ctrl.copied", "Copiado!"),
        ("overview.title", "Controle do Servidor e Visão Geral"),
        ("overview.desc", "Inicie, monitore, pareie dispositivos móveis e compile atualizações em segundo plano sem janelas pretas."),
        ("overview.serverCard", "Estado do Servidor"),
        ("overview.pid", "PID do Processo"),
        ("overview.uptime", "Modo"),
        ("overview.binary", "Executável do Servidor"),
        ("overview.clientDist", "Interface Web (Dist)"),
        ("overview.dataDir", "Pasta de Dados Protegida"),
        ("overview.vaultSafe", "Cofre criptografado, chaves, provedores e backups são preservados e nunca sobrescritos."),
        ("overview.buildCard", "Compilação e Atualização (Segundo Plano)"),
        ("overview.buildDesc", "Recompila o servidor Rust (detectando MSVC automaticamente) e o cliente web em segundo plano. A saída aparece ao vivo no botão Terminal no topo esquerdo."),
        ("overview.buildBtn", "Compilar / Atualizar App"),
        ("overview.buildingBtn", "Compilando..."),
        ("overview.standaloneNote", "Executando em modo instalado independente (binários pré-compilados incluídos)."),
        ("overview.pairingCard", "Pareamento Rápido"),
        ("overview.pairingHint", "Inicie o servidor para gerar o código de 6 dígitos e o QR Code da rede local."),
        ("overview.scanQr", "Escaneie no ModularChat ou câmera do celular para parear."),
        ("overview.zoomQr", "Ampliar"),
        ("overview.pcName", "Nome do PC"),
        ("overview.macAddress", "Endereço MAC"),
        ("overview.otherIps", "Adaptadores secundários"),
        ("overview.openInExplorer", "Abrir no Explorer"),
        ("overview.showDetails", "Ver detalhes"),
        ("overview.hideDetails", "Ocultar detalhes"),
        ("overview.buildOutputLabel", "Pasta de Saída do Build"),
        ("overview.buildOutputPlaceholder", "Padrão (dist-windows do repo)"),
        ("overview.desktop", "Área de Trabalho"),
        ("overview.clear", "Limpar"),
        ("overview.openFolder", "Abrir"),
        ("overview.startFirstForQr", "Inicie o servidor primeiro para gerar o QR Code de pareamento."),
        ("models.title", "Modelos e Provedores"),
        ("models.desc", "Configure diretamente o roteador LAN/OpenAI, Antigravity CLI, Gemma no Colab e modelos locais de memória."),
        ("models.lan.title", "Roteador LAN / Compatível com OpenAI"),
        ("models.lan.badge", "9Router / OpenRouter / Custom"),
        ("models.lan.desc", "Conecte ao 9Router, OpenRouter ou qualquer endpoint compatível com OpenAI. Salvo de forma atômica em providers.json preservando outros provedores, aliases e fallbacks."),
        ("models.lan.providerId", "ID do Provedor"),
        ("models.lan.baseUrl", "URL Base (/v1)"),
        ("models.lan.apiKey", "Chave de API (mascarada)"),
        ("models.lan.apiKeyPlaceholder", "Deixe em branco para manter a chave atual"),
        ("models.lan.apiKeySaved", "Chave salva configurada"),
        ("models.lan.reveal", "Mostrar"),
        ("models.lan.hide", "Ocultar"),
        ("models.lan.clearKey", "Limpar chave"),
        ("models.lan.models", "Modelos Padrão (separados por vírgula, opcional)"),
        ("models.lan.modelsHint", "Deixe vazio para descobrir modelos automaticamente via /v1/models."),
        ("models.lan.makeDefault", "Usar como provedor padrão"),
        ("models.lan.maxConcurrent", "Concorrência Máx. do Provedor"),
        ("models.lan.testBtn", "Testar Conexão e Buscar Modelos"),
        ("models.lan.saveBtn", "Salvar em providers.json"),
        ("models.lan.start9Router", "Iniciar 9Router"),
        ("models.lan.nineRouterRunning", "9Router ativo"),
        ("models.lan.nineRouterStopped", "9Router parado"),
        ("models.lan.existingProviders", "Outros provedores salvos em providers.json"),
        ("models.lan.httpNote", "Segurança desktop: use HTTPS para hosts remotos ou HTTP em localhost / 127.0.0.1."),
        ("models.ag.title", "Antigravity CLI (Gemini)"),
        ("models.ag.badge", "Gemini Helium / Neon"),
        ("models.ag.desc", "Integração ACP direta com o Antigravity CLI oficial (agy.exe) no perfil isolado do ModularChat."),
        ("models.ag.enable", "Ativar backend Antigravity CLI"),
        ("models.ag.binary", "Binário CLI Detectado"),
        ("models.ag.notFound", "Não encontrado (instale o agy ou informe o caminho)"),
        ("models.ag.authState", "Status da Conta"),
        ("models.ag.connected", "Conectado"),
        ("models.ag.disconnected", "Desconectado"),
        ("models.ag.needsLogin", "Login necessário"),
        ("models.ag.availableModels", "Rotas Disponíveis"),
        ("models.ag.loginBtn", "Conectar / Trocar Conta"),
        ("models.ag.logoutBtn", "Desconectar (só ModularChat)"),
        ("models.ag.testBtn", "Atualizar e Testar CLI"),
        ("models.ag.catalogTitle", "Modelos do CLI no App (Compilação e Servidor)"),
        ("models.ag.catalogDesc", "Detecta os modelos disponíveis no Antigravity CLI, permite escolher esforços e pensamento profundo e adicionar ao app em um clique. Também entra automaticamente na compilação."),
        ("models.ag.detectBtn", "Detectar Modelos do CLI"),
        ("models.ag.detectingBtn", "Detectando..."),
        ("models.ag.saveModelsBtn", "Salvar Modelos no App"),
        ("models.ag.addModel", "+ Adicionar"),
        ("models.ag.removeModel", "Remover"),
        ("models.ag.inApp", "No app"),
        ("models.ag.fromCli", "Disponível no CLI"),
        ("models.ag.deepThinking", "Pensamento profundo"),
        ("models.ag.noEfforts", "Sem níveis de esforço"),
        ("models.ag.modelsSaved", "Modelos CLI salvos e sincronizados para compilação."),
        ("models.img.title", "Gerador de Imagens de Cena (1366×768)"),
        ("models.img.badge", "Modular · {IMG}"),
        ("models.img.desc", "Gera ilustrações de cena a partir de qualquer mensagem ou ao incluir {IMG} no envio. Resolução travada no servidor em 1366×768 e salva nos dados do app."),
        ("models.img.enable", "Ativar geração de imagens de cena"),
        ("models.img.provider", "Provedor do Gerador de Imagens"),
        ("models.img.providerAg", "Antigravity CLI (Nano Banana 3)"),
        ("models.img.providerOpenAi", "Compatível com OpenAI (/v1/images/generations)"),
        ("models.img.providerCustom", "Endpoint HTTP Personalizado"),
        ("models.img.baseUrl", "URL do Endpoint"),
        ("models.img.model", "ID do Modelo de Imagem"),
        ("models.img.apiKey", "Chave de API (mascarada)"),
        ("models.img.stylePrompt", "Estilo Visual Opcional"),
        ("models.img.stylePlaceholder", "Ex.: anime painterly, iluminação cinematográfica"),
        ("models.img.lockedHint", "Resolução travada no servidor: 1366×768 (16:9) · Gatilho na mensagem: {IMG}"),
        ("models.img.saveBtn", "Salvar Gerador de Imagens"),
        ("models.colab.title", "Gemma no Colab e Memória Local"),
        ("models.colab.badge", "Colab L4 + llama.cpp"),
        ("models.colab.desc", "Configure o Gemma 4 31B no Google Colab (salvo em remote-llm.json) e caminhos opcionais de modelos locais GGUF."),
        ("models.colab.enable", "Ativar LLM Remoto no Colab"),
        ("models.colab.baseUrl", "URL do Gateway Colab (/v1)"),
        ("models.colab.apiKey", "Chave de API do Gateway"),
        ("models.colab.model", "ID do Modelo"),
        ("models.colab.testBtn", "Testar Conexão (/health)"),
        ("models.colab.saveBtn", "Salvar remote-llm.json"),
        ("models.colab.sessionActions", "Controles da Sessão Colab L4"),
        ("models.colab.statusBtn", "Ver Status do Colab"),
        ("models.colab.stopBtn", "Parar GPU do Colab"),
        ("models.colab.switchBtn", "Trocar Conta do Colab"),
        ("models.local.title", "Modelos Locais de Memória (llama.cpp, opcional)"),
        ("models.local.enable", "Ativar modelos locais de memória"),
        ("models.local.home", "Pasta Local de Modelos (MC_LOCAL_HOME)"),
        ("models.local.server", "llama-server.exe (LLAMA_SERVER)"),
        ("models.local.chatModel", "GGUF de Memória (LOCAL_CHAT_MODEL)"),
        ("models.local.embedModel", "GGUF de Embedding (LOCAL_EMBED_MODEL)"),
        ("models.local.idleMs", "Tempo Ocioso p/ Descarregar (ms)"),
        ("models.local.saveBtn", "Salvar Caminhos Locais"),
        ("accounts.title", "Contas e Pareamento de Dispositivos"),
        ("accounts.desc", "Troque contas Google com segurança sem mexer no seu cofre criptografado nem nas sessões do sistema."),
        ("accounts.agCard", "Conta Google do Antigravity CLI"),
        ("accounts.agNote", "Desconectar limpa apenas o perfil isolado do ModularChat; sua sessão principal do Antigravity CLI neste PC é preservada."),
        ("accounts.colabCard", "Conta Google Colab"),
        ("accounts.colabNote", "Use a CLI do Colab para consultar compute units ou trocar a conta Google das sessões Gemma 4 31B."),
        ("accounts.colabCli", "CLI do Colab"),
        ("settings.title", "Configurações do Servidor"),
        ("settings.desc", "Personalize pasta de dados, rede e limites de tokens/contexto. Salvo de forma atômica em launcher-config.json."),
        ("settings.storageCard", "Pasta de Dados e Segurança"),
        ("settings.appearanceSaved", "Aparência atualizada."),
        ("settings.corePromptCard", "Core Prompt (Runtime)"),
        ("settings.corePromptDefaultBadge", "Padrão embutido"),
        ("settings.corePromptCustomBadge", "Personalizado (core-prompt.txt)"),
        ("settings.corePromptDesc", "Edita DATA_DIR/core-prompt.txt diretamente. As alterações valem na próxima resposta sem reiniciar o servidor e ficam só nos seus dados locais (nunca entram no Git nem nas releases)."),
        ("settings.corePromptHint", "Preserve marcadores como {{persona}}, {{format_rules}}, {{dialogue}}, {{size_target}}, {{turn_control}} e {{content_block}}."),
        ("settings.corePromptSave", "Salvar Core Prompt"),
        ("settings.corePromptReset", "Restaurar Padrão"),
        ("settings.corePromptSaved", "Core prompt salvo em DATA_DIR/core-prompt.txt."),
        ("settings.corePromptResetDone", "Core prompt padrão restaurado."),
        ("settings.corePromptChars", "car."),
        ("settings.dataDir", "Pasta de Dados (DATA_DIR)"),
        ("settings.browse", "Procurar..."),
        ("settings.dataWarn", "Trava de Segurança: alterar a Pasta de Dados apenas aponta o servidor para ela sem copiar, alterar ou apagar arquivos pessoais ou cofres."),
        ("settings.networkCard", "Rede e Segurança"),
        ("settings.host", "Endereço de Escuta (HOST)"),
        ("settings.hostLan", "0.0.0.0 (Permitir Celular na LAN + PC)"),
        ("settings.hostLocal", "127.0.0.1 (Somente este PC)"),
        ("settings.port", "Porta do Servidor (PORT)"),
        ("settings.requirePairing", "Exigir pareamento por código de 6 dígitos"),
        ("settings.pairingLanHint", "Ativado automaticamente ao escutar na rede local (0.0.0.0)."),
        ("settings.auto9Router", "Iniciar 9Router junto com o servidor"),
        ("settings.nineRouterPort", "Porta do 9Router"),
        ("settings.tokensCard", "Limites de Tokens e Concorrência"),
        ("settings.contextLimit", "Limite Padrão de Contexto (tokens)"),
        ("settings.contextHint", "Enviado como MC_DEFAULT_CONTEXT_HARD_LIMIT quando o chat não define limite próprio."),
        ("settings.maxGenerations", "Máx. de Gerações Paralelas"),
        ("settings.maxConcurrent", "Máx. de Requisições Simultâneas por Provedor"),
        ("settings.maxConcurrentHint", "0 = ilimitado, 1–32 por URL base normalizada."),
        ("settings.saveBtn", "Salvar Configurações"),
        ("settings.savedMsg", "Configurações salvas com segurança."),
        ("settings.restartHint", "Reinicie o servidor para aplicar as variáveis atualizadas."),
        ("terminal.title", "Console em Tempo Real"),
        ("terminal.empty", "Nenhuma saída ainda. Inicie o servidor, compile ou teste uma conexão para acompanhar os logs ao vivo."),
        ("terminal.clear", "Limpar"),
        ("terminal.copy", "Copiar"),
        ("terminal.autoScroll", "Rolar automaticamente"),
        ("terminal.close", "Fechar"),
        ("toast.saved", "Salvo com sucesso"),
        ("toast.error", "Falha na operação"),
        ("toast.testOk", "Conexão bem-sucedida"),
        ("toast.testFail", "Falha na conexão"),
    ])
}

fn dict_zh_tw() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("app.title", "ModularChat 5.1.2 — 伺服器管理器"),
        ("app.brand", "ModularChat 5.1.2"),
        ("app.subtitle", "原生 Rust 伺服器管理器"),
        ("header.terminal", "終端機"),
        ("header.terminalTooltip", "切換即時後端、建置與伺服器主控台記錄"),
        ("header.themeTooltip", "切換深色與淺色模式"),
        ("header.themeDark", "深色"),
        ("header.themeLight", "淺色"),
        ("header.iconTooltip", "切換電腦版應用程式圖示（深色 / 淺色 Pierogi）"),
        ("header.iconDark", "深色圖示"),
        ("header.iconLight", "淺色圖示"),
        ("status.running", "執行中"),
        ("status.starting", "啟動中"),
        ("status.stopping", "停止中"),
        ("status.building", "建置中"),
        ("status.stopped", "已停止"),
        ("status.error", "錯誤"),
        ("nav.overview", "總覽與伺服器"),
        ("nav.models", "模型與供應商"),
        ("nav.accounts", "帳號與配對"),
        ("nav.settings", "伺服器設定"),
        ("ctrl.start", "啟動伺服器"),
        ("ctrl.stop", "停止伺服器"),
        ("ctrl.restart", "重新啟動"),
        ("ctrl.openChat", "開啟聊天介面"),
        ("ctrl.localUrl", "本機網址"),
        ("ctrl.lanUrl", "區網網址（手機）"),
        ("ctrl.pairingCode", "配對驗證碼"),
        ("ctrl.refreshCode", "重新產生"),
        ("ctrl.copy", "複製"),
        ("ctrl.copied", "已複製！"),
        ("overview.title", "伺服器控制與總覽"),
        ("overview.desc", "在背景靜默啟動、監控、配對行動裝置與編譯更新，不彈出外部命令列視窗。"),
        ("overview.serverCard", "伺服器執行狀態"),
        ("overview.pid", "處理程序 PID"),
        ("overview.uptime", "執行模式"),
        ("overview.binary", "伺服器執行檔"),
        ("overview.clientDist", "網頁介面套件"),
        ("overview.dataDir", "受保護資料目錄"),
        ("overview.vaultSafe", "加密保險庫、金鑰、供應商設定與備份皆安全保留，絕不覆寫。"),
        ("overview.buildCard", "背景建置與更新"),
        ("overview.buildDesc", "於背景靜默重新編譯 Rust 伺服器（自動偵測 MSVC）與網頁前端。輸出會即時串流至左上角終端機面板。"),
        ("overview.buildBtn", "編譯 / 更新應用程式"),
        ("overview.buildingBtn", "編譯中..."),
        ("overview.standaloneNote", "目前以獨立安裝模式執行（已內含預編譯執行檔）。"),
        ("overview.pairingCard", "快速配對"),
        ("overview.pairingHint", "啟動伺服器後即可顯示 6 位數配對碼與區網 QR Code。"),
        ("overview.scanQr", "用 ModularChat 或手機相機掃描即可一鍵配對。"),
        ("overview.zoomQr", "放大"),
        ("overview.pcName", "電腦名稱"),
        ("overview.macAddress", "MAC 位址"),
        ("overview.otherIps", "次要網路介面"),
        ("overview.openInExplorer", "在檔案總管中開啟"),
        ("overview.showDetails", "顯示詳細資訊"),
        ("overview.hideDetails", "隱藏詳細資訊"),
        ("overview.buildOutputLabel", "建置輸出資料夾"),
        ("overview.buildOutputPlaceholder", "預設（儲存庫 dist-windows）"),
        ("overview.desktop", "桌面"),
        ("overview.clear", "清除"),
        ("overview.openFolder", "開啟"),
        ("overview.startFirstForQr", "請先啟動伺服器以產生配對 QR Code。"),
        ("models.title", "模型與供應商"),
        ("models.desc", "直接設定區網/OpenAI 路由器、Antigravity CLI、Colab Gemma 4 與選用的本機記憶模型。"),
        ("models.lan.title", "區網 / OpenAI 相容路由器"),
        ("models.lan.badge", "9Router / OpenRouter / 自訂"),
        ("models.lan.desc", "連線至 9Router、OpenRouter 或任何 OpenAI 相容端點。以原子方式寫入 providers.json，並完整保留其他供應商、別名與備援設定。"),
        ("models.lan.providerId", "供應商 ID"),
        ("models.lan.baseUrl", "基礎網址 (/v1)"),
        ("models.lan.apiKey", "API 金鑰（已遮罩）"),
        ("models.lan.apiKeyPlaceholder", "留空以保留現有金鑰"),
        ("models.lan.apiKeySaved", "已設定儲存的金鑰"),
        ("models.lan.reveal", "顯示"),
        ("models.lan.hide", "隱藏"),
        ("models.lan.clearKey", "清除金鑰"),
        ("models.lan.models", "預設模型（以逗號分隔，選填）"),
        ("models.lan.modelsHint", "留空即可透過 /v1/models 自動探索可用模型。"),
        ("models.lan.makeDefault", "設為預設供應商"),
        ("models.lan.maxConcurrent", "供應商最大並行數"),
        ("models.lan.testBtn", "測試連線並取得模型"),
        ("models.lan.saveBtn", "儲存至 providers.json"),
        ("models.lan.start9Router", "啟動 9Router"),
        ("models.lan.nineRouterRunning", "9Router 運作中"),
        ("models.lan.nineRouterStopped", "9Router 未啟動"),
        ("models.lan.existingProviders", "providers.json 中其他已儲存供應商"),
        ("models.lan.httpNote", "桌面安全規則：遠端主機請使用 HTTPS，本機可使用 localhost / 127.0.0.1 HTTP。"),
        ("models.ag.title", "Antigravity CLI（Gemini）"),
        ("models.ag.badge", "Gemini Helium / Neon"),
        ("models.ag.desc", "透過 ModularChat 隔離設定檔直接以 ACP 整合官方 Antigravity CLI（agy.exe）。"),
        ("models.ag.enable", "啟用 Antigravity CLI 後端"),
        ("models.ag.binary", "偵測到的 CLI 執行檔"),
        ("models.ag.notFound", "找不到執行檔（請安裝 agy 或設定路徑）"),
        ("models.ag.authState", "帳號狀態"),
        ("models.ag.connected", "已連線"),
        ("models.ag.disconnected", "已中斷"),
        ("models.ag.needsLogin", "需要登入"),
        ("models.ag.availableModels", "可用路由"),
        ("models.ag.loginBtn", "連線 / 切換帳號"),
        ("models.ag.logoutBtn", "中斷連線（僅限 ModularChat）"),
        ("models.ag.testBtn", "重新整理並檢查 CLI"),
        ("models.ag.catalogTitle", "應用程式中的 CLI 模型（編譯與伺服器）"),
        ("models.ag.catalogDesc", "偵測 Antigravity CLI 可用模型，設定推理力度與深度思考，一鍵加入應用程式並於編譯時自動寫入。"),
        ("models.ag.detectBtn", "偵測 CLI 模型"),
        ("models.ag.detectingBtn", "偵測中..."),
        ("models.ag.saveModelsBtn", "儲存模型至應用程式"),
        ("models.ag.addModel", "+ 加入"),
        ("models.ag.removeModel", "移除"),
        ("models.ag.inApp", "已在應用中"),
        ("models.ag.fromCli", "CLI 可用"),
        ("models.ag.deepThinking", "深度思考"),
        ("models.ag.noEfforts", "無力度選項"),
        ("models.ag.modelsSaved", "已儲存並同步 CLI 模型以供編譯。"),
        ("models.img.title", "場景圖片生成器（1366×768）"),
        ("models.img.badge", "模組化 · {IMG}"),
        ("models.img.desc", "從任何回覆區塊或在訊息中加入 {IMG} 生成場景插畫。解析度於伺服器端鎖定為 1366×768 並索引於應用程式資料中。"),
        ("models.img.enable", "啟用場景圖片生成"),
        ("models.img.provider", "圖片生成後端"),
        ("models.img.providerAg", "Antigravity CLI（Nano Banana 3）"),
        ("models.img.providerOpenAi", "OpenAI 相容（/v1/images/generations）"),
        ("models.img.providerCustom", "自訂 HTTP 端點"),
        ("models.img.baseUrl", "端點網址"),
        ("models.img.model", "圖片模型 ID"),
        ("models.img.apiKey", "API 金鑰（已遮罩）"),
        ("models.img.stylePrompt", "選用視覺風格提示"),
        ("models.img.stylePlaceholder", "例：日系手繪風格、電影光影"),
        ("models.img.lockedHint", "伺服器鎖定解析度：1366×768 (16:9) · 訊息觸發詞：{IMG}"),
        ("models.img.saveBtn", "儲存圖片生成器"),
        ("models.colab.title", "Colab Gemma 與本機記憶模型"),
        ("models.colab.badge", "Colab L4 + llama.cpp"),
        ("models.colab.desc", "設定 Google Colab 上的 Gemma 4 31B（寫入 remote-llm.json）與選用的本機 GGUF 記憶模型。"),
        ("models.colab.enable", "啟用遠端 Colab LLM"),
        ("models.colab.baseUrl", "Colab 閘道網址 (/v1)"),
        ("models.colab.apiKey", "閘道 API 金鑰"),
        ("models.colab.model", "模型 ID"),
        ("models.colab.testBtn", "測試連線 (/health)"),
        ("models.colab.saveBtn", "儲存 remote-llm.json"),
        ("models.colab.sessionActions", "Colab L4 工作階段控制"),
        ("models.colab.statusBtn", "檢查 Colab 狀態"),
        ("models.colab.stopBtn", "停止 Colab GPU"),
        ("models.colab.switchBtn", "切換 Colab 帳號"),
        ("models.local.title", "本機記憶模型（llama.cpp，選用）"),
        ("models.local.enable", "啟用本機記憶模型"),
        ("models.local.home", "本機模型目錄 (MC_LOCAL_HOME)"),
        ("models.local.server", "llama-server.exe (LLAMA_SERVER)"),
        ("models.local.chatModel", "記憶模型 GGUF (LOCAL_CHAT_MODEL)"),
        ("models.local.embedModel", "嵌入模型 GGUF (LOCAL_EMBED_MODEL)"),
        ("models.local.idleMs", "閒置卸載逾時 (ms)"),
        ("models.local.saveBtn", "儲存本機模型路徑"),
        ("accounts.title", "帳號與裝置配對"),
        ("accounts.desc", "安全切換 Google 帳號，不會更動加密聊天保險庫或系統主工作階段。"),
        ("accounts.agCard", "Antigravity CLI Google 帳號"),
        ("accounts.agNote", "中斷連線只會清除 ModularChat 的隔離標記，您電腦上原有的 Antigravity CLI 工作階段將保持不變。"),
        ("accounts.colabCard", "Google Colab 帳號"),
        ("accounts.colabNote", "透過 Colab CLI 查看運算額度或切換 Gemma 4 31B 所使用的 Google 帳號。"),
        ("accounts.colabCli", "Colab CLI"),
        ("settings.title", "伺服器設定"),
        ("settings.desc", "自訂資料目錄、網路繫結與 Token/上下文上限。以原子方式儲存至 launcher-config.json。"),
        ("settings.storageCard", "資料目錄與安全保護"),
        ("settings.appearanceSaved", "外觀已更新。"),
        ("settings.corePromptCard", "Core Prompt（執行期覆寫）"),
        ("settings.corePromptDefaultBadge", "內建預設"),
        ("settings.corePromptCustomBadge", "自訂 (core-prompt.txt)"),
        ("settings.corePromptDesc", "直接編輯 DATA_DIR/core-prompt.txt。儲存後下一則回覆即生效，無需重啟伺服器，且僅保留於本機資料夾（絕不會寫入 Git 或發行版）。"),
        ("settings.corePromptHint", "請保留 {{persona}}、{{format_rules}}、{{dialogue}}、{{size_target}}、{{turn_control}} 與 {{content_block}} 等預留位置。"),
        ("settings.corePromptSave", "儲存 Core Prompt"),
        ("settings.corePromptReset", "還原預設"),
        ("settings.corePromptSaved", "已儲存至 DATA_DIR/core-prompt.txt。"),
        ("settings.corePromptResetDone", "已還原內建預設 Core Prompt。"),
        ("settings.corePromptChars", "字元"),
        ("settings.dataDir", "資料目錄 (DATA_DIR)"),
        ("settings.browse", "瀏覽..."),
        ("settings.dataWarn", "安全鎖：變更資料目錄僅會將伺服器指向該資料夾，絕不會複製、修改或刪除既有的個人檔案或保險庫。"),
        ("settings.networkCard", "網路與安全性"),
        ("settings.host", "監聽位址 (HOST)"),
        ("settings.hostLan", "0.0.0.0（允許區網手機 + 本機）"),
        ("settings.hostLocal", "127.0.0.1（僅限本機）"),
        ("settings.port", "伺服器連接埠 (PORT)"),
        ("settings.requirePairing", "強制要求 6 位數裝置配對"),
        ("settings.pairingLanHint", "於區網監聽 (0.0.0.0) 時會自動啟用。"),
        ("settings.auto9Router", "隨伺服器自動啟動 9Router"),
        ("settings.nineRouterPort", "9Router 連接埠"),
        ("settings.tokensCard", "Token 與並行上限"),
        ("settings.contextLimit", "預設上下文硬上限 (tokens)"),
        ("settings.contextHint", "當對話未自訂上限時，以 MC_DEFAULT_CONTEXT_HARD_LIMIT 傳入。"),
        ("settings.maxGenerations", "最大並行生成數"),
        ("settings.maxConcurrent", "單一上游最大並行請求數"),
        ("settings.maxConcurrentHint", "0 = 無限制，1–32（依正規化上游網址計算）。"),
        ("settings.saveBtn", "儲存伺服器設定"),
        ("settings.savedMsg", "設定已安全儲存。"),
        ("settings.restartHint", "重新啟動伺服器以套用更新後的環境變數。"),
        ("terminal.title", "即時主控台輸出"),
        ("terminal.empty", "尚無主控台輸出。啟動伺服器、執行編譯或測試連線即可檢視即時記錄。"),
        ("terminal.clear", "清除"),
        ("terminal.copy", "複製"),
        ("terminal.autoScroll", "自動捲動"),
        ("terminal.close", "關閉"),
        ("toast.saved", "儲存成功"),
        ("toast.error", "操作失敗"),
        ("toast.testOk", "連線成功"),
        ("toast.testFail", "連線失敗"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn locale_mapping_covers_pt_zh_en_and_defaults_other_to_en() {
        assert_eq!(map_locale_to_lang(Some("pt-BR")), Lang::PtBr);
        assert_eq!(map_locale_to_lang(Some("pt-PT")), Lang::PtBr);
        assert_eq!(map_locale_to_lang(Some("pt_BR")), Lang::PtBr);
        assert_eq!(map_locale_to_lang(Some("PT")), Lang::PtBr);

        assert_eq!(map_locale_to_lang(Some("zh-TW")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh-Hant-TW")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh-HK")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh_CN")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh")), Lang::ZhTw);

        assert_eq!(map_locale_to_lang(Some("en-US")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("en-GB")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("en")), Lang::En);

        // Fallback to English for any other or unrecognized locale
        assert_eq!(map_locale_to_lang(Some("ja-JP")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("es-ES")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("fr-FR")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("de-DE")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("unknown")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("")), Lang::En);
        assert_eq!(map_locale_to_lang(None), Lang::En);
    }

    #[test]
    fn all_three_language_dictionaries_have_exact_key_parity_and_non_empty_values() {
        let en = dictionary(Lang::En);
        let pt = dictionary(Lang::PtBr);
        let zh = dictionary(Lang::ZhTw);

        let en_keys: BTreeSet<&str> = en.keys().copied().collect();
        let pt_keys: BTreeSet<&str> = pt.keys().copied().collect();
        let zh_keys: BTreeSet<&str> = zh.keys().copied().collect();

        assert_eq!(
            en_keys, pt_keys,
            "pt-BR keys diverge from en: missing={:?}, extra={:?}",
            en_keys.difference(&pt_keys).collect::<Vec<_>>(),
            pt_keys.difference(&en_keys).collect::<Vec<_>>()
        );
        assert_eq!(
            en_keys, zh_keys,
            "zh-TW keys diverge from en: missing={:?}, extra={:?}",
            en_keys.difference(&zh_keys).collect::<Vec<_>>(),
            zh_keys.difference(&en_keys).collect::<Vec<_>>()
        );

        for (lang, dict) in [("en", &en), ("pt-BR", &pt), ("zh-TW", &zh)] {
            for (k, v) in dict {
                assert!(
                    !v.trim().is_empty(),
                    "empty translation for key `{k}` in `{lang}`"
                );
            }
            assert!(
                dict["app.title"].contains("5.1.2") && dict["app.brand"].contains("5.1.2"),
                "expected 5.1.2 version labels in `{lang}`"
            );
            assert!(
                dict["overview.pairingCard"].chars().count() <= 20,
                "sidebar pairing title too long in `{lang}`: `{}`",
                dict["overview.pairingCard"]
            );
            for removed in [
                "accounts.devicesCard",
                "accounts.devicesNote",
                "accounts.openBrowserNote",
            ] {
                assert!(
                    !dict.contains_key(removed),
                    "duplicate pairing key `{removed}` should be removed from `{lang}`"
                );
            }
        }
    }
}
