//! Multilingual installer strings (`en`, `pt-BR`, `zh-TW`) with Windows locale auto-detection
//! and deterministic fallback to English (`en`).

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

pub fn map_locale_to_lang(locale: Option<&str>) -> Lang {
    let Some(raw) = locale else {
        return Lang::En;
    };
    let norm = raw.trim().replace('_', "-").to_ascii_lowercase();
    if norm.is_empty() {
        return Lang::En;
    }
    match norm.split('-').next().unwrap_or_default() {
        "pt" => Lang::PtBr,
        "zh" => Lang::ZhTw,
        "en" => Lang::En,
        _ => Lang::En,
    }
}

pub fn detect_system_locale_raw() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            let trimmed = s.trim();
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
        ("window.title", "ModularChat 5.0.3 — Setup"),
        ("brand.title", "ModularChat 5.0.3"),
        ("brand.subtitle", "Native Rust Windows Installer"),
        ("step.1", "1. Locations"),
        ("step.2", "2. Installing"),
        ("step.3", "3. Ready"),
        ("welcome.heading", "Install ModularChat 5.0.3"),
        ("welcome.desc", "Installs the native Rust PC Server Manager, encrypted Rust server, and web UI bundle. Temporary staging files are extracted in %TEMP% and deleted automatically."),
        ("field.installDir", "Installation Directory"),
        ("field.dataDir", "Data Directory (Encrypted Vault & Settings)"),
        ("field.browse", "Browse..."),
        ("opt.startMenu", "Create Start Menu shortcut (ModularChat 5.0.3)"),
        ("opt.desktop", "Create Desktop shortcut"),
        ("safety.notice", "Personal Data Protection: Existing encrypted vaults, keys, providers.json, remote-llm.json, .env, and backups are NEVER overwritten or deleted during install or uninstall."),
        ("btn.install", "Install ModularChat 5.0.3"),
        ("btn.cancel", "Cancel"),
        ("btn.finish", "Finish"),
        ("progress.heading", "Installing ModularChat 5.0.3..."),
        ("progress.staging", "Extracting payload into temporary staging folder (%TEMP%)..."),
        ("progress.copying", "Copying ModularChat binaries and web UI files..."),
        ("progress.shortcuts", "Registering shortcuts and safe uninstaller..."),
        ("progress.cleanup", "Cleaning temporary staging files..."),
        ("done.heading", "Installation Complete"),
        ("done.desc", "ModularChat 5.0.3 has been installed cleanly. Temporary staging files were removed and your personal data directory is safe."),
        ("done.installPath", "Installed to"),
        ("done.dataPath", "Data directory"),
        ("done.launch", "Launch ModularChat 5.0.3 Server Manager now"),
        ("err.prefix", "Installation failed"),
    ])
}

fn dict_pt_br() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("window.title", "ModularChat 5.0.3 — Instalador"),
        ("brand.title", "ModularChat 5.0.3"),
        ("brand.subtitle", "Instalador Nativo em Rust para Windows"),
        ("step.1", "1. Pastas"),
        ("step.2", "2. Instalando"),
        ("step.3", "3. Concluído"),
        ("welcome.heading", "Instalar ModularChat 5.0.3"),
        ("welcome.desc", "Instala o Gerenciador de Servidor nativo em Rust, o servidor criptografado e a interface web. Arquivos temporários são extraídos em %TEMP% e removidos automaticamente."),
        ("field.installDir", "Pasta de Instalação"),
        ("field.dataDir", "Pasta de Dados (Cofre Criptografado e Configurações)"),
        ("field.browse", "Procurar..."),
        ("opt.startMenu", "Criar atalho no Menu Iniciar (ModularChat 5.0.3)"),
        ("opt.desktop", "Criar atalho na Área de Trabalho"),
        ("safety.notice", "Proteção de Dados Pessoais: cofres criptografados, chaves, providers.json, remote-llm.json, .env e backups existentes NUNCA são sobrescritos ou apagados na instalação ou desinstalação."),
        ("btn.install", "Instalar ModularChat 5.0.3"),
        ("btn.cancel", "Cancelar"),
        ("btn.finish", "Concluir"),
        ("progress.heading", "Instalando ModularChat 5.0.3..."),
        ("progress.staging", "Extraindo pacote na pasta temporária (%TEMP%)..."),
        ("progress.copying", "Copiando binários do ModularChat e interface web..."),
        ("progress.shortcuts", "Registrando atalhos e desinstalador seguro..."),
        ("progress.cleanup", "Limpando arquivos temporários..."),
        ("done.heading", "Instalação Concluída"),
        ("done.desc", "O ModularChat 5.0.3 foi instalado com sucesso. A pasta temporária foi limpa e seus dados pessoais estão protegidos."),
        ("done.installPath", "Instalado em"),
        ("done.dataPath", "Pasta de dados"),
        ("done.launch", "Abrir o Gerenciador do ModularChat 5.0.3 agora"),
        ("err.prefix", "Falha na instalação"),
    ])
}

fn dict_zh_tw() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("window.title", "ModularChat 5.0.3 — 安裝程式"),
        ("brand.title", "ModularChat 5.0.3"),
        ("brand.subtitle", "原生 Rust Windows 安裝程式"),
        ("step.1", "1. 安裝位置"),
        ("step.2", "2. 安裝中"),
        ("step.3", "3. 完成"),
        ("welcome.heading", "安裝 ModularChat 5.0.3"),
        ("welcome.desc", "安裝原生 Rust 伺服器管理器、加密伺服器與網頁介面套件。暫存檔案僅解壓縮於 %TEMP% 並於完成後自動清除。"),
        ("field.installDir", "安裝目錄"),
        ("field.dataDir", "資料目錄（加密保險庫與設定）"),
        ("field.browse", "瀏覽..."),
        ("opt.startMenu", "建立開始功能表捷徑（ModularChat 5.0.3）"),
        ("opt.desktop", "建立桌面捷徑"),
        ("safety.notice", "個人資料保護：既有的加密保險庫、金鑰、providers.json、remote-llm.json、.env 與備份在安裝或解除安裝時絕不會被覆寫或刪除。"),
        ("btn.install", "安裝 ModularChat 5.0.3"),
        ("btn.cancel", "取消"),
        ("btn.finish", "完成"),
        ("progress.heading", "正在安裝 ModularChat 5.0.3..."),
        ("progress.staging", "正在解壓縮安裝套件至暫存目錄 (%TEMP%)..."),
        ("progress.copying", "正在複製 ModularChat 執行檔與網頁介面..."),
        ("progress.shortcuts", "正在建立捷徑與安全解除安裝程式..."),
        ("progress.cleanup", "正在清除暫存檔案..."),
        ("done.heading", "安裝完成"),
        ("done.desc", "ModularChat 5.0.3 已順利安裝。所有暫存檔案已清除，您的個人資料目錄完整保留。"),
        ("done.installPath", "安裝位置"),
        ("done.dataPath", "資料目錄"),
        ("done.launch", "立即啟動 ModularChat 5.0.3 伺服器管理器"),
        ("err.prefix", "安裝失敗"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn installer_locale_mapping_and_fallback_to_en() {
        assert_eq!(map_locale_to_lang(Some("pt-BR")), Lang::PtBr);
        assert_eq!(map_locale_to_lang(Some("pt-PT")), Lang::PtBr);
        assert_eq!(map_locale_to_lang(Some("zh-TW")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh-Hant")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("zh-CN")), Lang::ZhTw);
        assert_eq!(map_locale_to_lang(Some("en-US")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("es-MX")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("ko-KR")), Lang::En);
        assert_eq!(map_locale_to_lang(Some("")), Lang::En);
        assert_eq!(map_locale_to_lang(None), Lang::En);
    }

    #[test]
    fn installer_dictionaries_have_exact_key_parity() {
        let en = dictionary(Lang::En);
        let pt = dictionary(Lang::PtBr);
        let zh = dictionary(Lang::ZhTw);

        let en_keys: BTreeSet<&str> = en.keys().copied().collect();
        let pt_keys: BTreeSet<&str> = pt.keys().copied().collect();
        let zh_keys: BTreeSet<&str> = zh.keys().copied().collect();

        assert_eq!(en_keys, pt_keys);
        assert_eq!(en_keys, zh_keys);
        for dict in [&en, &pt, &zh] {
            for (k, v) in dict {
                assert!(!v.trim().is_empty(), "empty key `{k}`");
            }
            assert!(dict["window.title"].contains("5.0.3"));
            assert!(dict["brand.title"].contains("5.0.3"));
        }
    }
}
