use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub permissions: Vec<String>,
    pub match_urls: Vec<String>,
    pub inject_css: String,
    pub inject_js: String,
    pub enabled: bool,
}

pub struct PluginHost {
    pub plugins_dir: PathBuf,
    pub plugins: Vec<PluginManifest>,
}

impl PluginHost {
    pub fn load_default() -> Self {
        let dir = default_plugins_dir();
        Self::load_from_dir(dir)
    }

    pub fn load_from_dir(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let mut host = Self {
            plugins_dir: dir,
            plugins: Vec::new(),
        };
        host.reload();
        if host.plugins.is_empty() {
            host.seed_starter_plugins();
            host.reload();
        }
        host
    }

    pub fn reload(&mut self) {
        self.plugins.clear();
        if let Ok(entries) = std::fs::read_dir(&self.plugins_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        if let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) {
                            self.plugins.push(manifest);
                        }
                    }
                }
            }
        }
        self.plugins.sort_by(|a, b| a.name.cmp(&b.name));
    }

    fn seed_starter_plugins(&self) {
        let starter_plugins = vec![
            PluginManifest {
                id: "samarium-word-counter".to_string(),
                name: "Page Word Counter".to_string(),
                version: "1.0.0".to_string(),
                description: "Logs the active page's word count and reading time to the JS Console.".to_string(),
                permissions: vec!["page:read".to_string(), "console:log".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: String::new(),
                inject_js: r#"
                    var words = document.bodyText.trim().split(/\s+/).filter(Boolean).length;
                    var mins = Math.max(1, Math.round(words / 220));
                    console.log("[Page Word Counter]", document.title, "-", words, "words (~" + mins + " min read)");
                "#
                .trim()
                .to_string(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-dark-reader-lite".to_string(),
                name: "Dark Reader Lite".to_string(),
                version: "1.0.0".to_string(),
                description: "Applies a gentle dark reading surface to bright websites.".to_string(),
                permissions: vec!["css:inject".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: "body { background-color: #141821; color: #e2e8f0; } a { color: #818cf8; }".to_string(),
                inject_js: String::new(),
                enabled: false,
            },
        ];

        for plugin in starter_plugins {
            let _ = self.save_plugin_to_disk(&plugin);
        }
    }

    pub fn save_plugin(&mut self, manifest: PluginManifest) -> Result<(), PluginError> {
        self.save_plugin_to_disk(&manifest)?;
        self.reload();
        Ok(())
    }

    fn save_plugin_to_disk(&self, manifest: &PluginManifest) -> Result<(), PluginError> {
        let file = self.plugins_dir.join(format!("{}.json", manifest.id));
        let json = serde_json::to_string_pretty(manifest)?;
        std::fs::write(file, json)?;
        Ok(())
    }

    pub fn toggle_plugin(&mut self, id: &str) {
        if let Some(p) = self.plugins.iter_mut().find(|p| p.id == id) {
            p.enabled = !p.enabled;
            let cloned = p.clone();
            let _ = self.save_plugin_to_disk(&cloned);
        }
    }

    pub fn delete_plugin(&mut self, id: &str) {
        let file = self.plugins_dir.join(format!("{id}.json"));
        let _ = std::fs::remove_file(file);
        self.reload();
    }

    pub fn matching_plugins(&self, url: &str) -> Vec<PluginManifest> {
        self.plugins
            .iter()
            .filter(|p| p.enabled && p.match_urls.iter().any(|m| matches_pattern(m, url)))
            .cloned()
            .collect()
    }

    /// Built-in 1-click extension catalog for the Extensions Store.
    pub fn builtin_catalog() -> Vec<PluginManifest> {
        vec![
            PluginManifest {
                id: "samarium-word-counter".to_string(),
                name: "Page Word Counter".to_string(),
                version: "1.0.0".to_string(),
                description: "Logs the active page's word count and reading time to the JS Console.".to_string(),
                permissions: vec!["page:read".to_string(), "console:log".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: String::new(),
                inject_js: "var w=document.bodyText.trim().split(/\\s+/).filter(Boolean).length;console.log('[Word Counter]',document.title,'-',w,'words');".to_string(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-dark-reader-lite".to_string(),
                name: "Dark Reader Lite".to_string(),
                version: "1.0.0".to_string(),
                description: "Applies a gentle dark carbon reading surface to bright websites.".to_string(),
                permissions: vec!["css:inject".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: "body { background-color: #12141a !important; color: #e2e8f0 !important; } a { color: #818cf8 !important; }".to_string(),
                inject_js: String::new(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-sponsorblock-lite".to_string(),
                name: "SponsorBlock Lite (YouTube)".to_string(),
                version: "1.0.0".to_string(),
                description: "Auto-hides YouTube promo shelves, shorts clutter, and sponsor banners.".to_string(),
                permissions: vec!["css:inject".to_string()],
                match_urls: vec!["*.youtube.com".to_string()],
                inject_css: "ytd-merch-shelf-renderer, ytd-reel-shelf-renderer, ytd-statement-banner-renderer { display: none !important; }".to_string(),
                inject_js: String::new(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-focus-reader".to_string(),
                name: "Focus Reading Width".to_string(),
                version: "1.0.0".to_string(),
                description: "Centers long articles with comfortable line-height for effortless reading.".to_string(),
                permissions: vec!["css:inject".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: "article, main { max-width: 78ch; margin-left: auto; margin-right: auto; line-height: 1.68; }".to_string(),
                inject_js: String::new(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-json-viewer".to_string(),
                name: "Clean JSON & Code Contrast".to_string(),
                version: "1.0.0".to_string(),
                description: "Enhances monospace readability on raw JSON, code blocks, and API pages.".to_string(),
                permissions: vec!["css:inject".to_string()],
                match_urls: vec!["*".to_string()],
                inject_css: "pre, code { font-family: Consolas, monospace !important; line-height: 1.5 !important; }".to_string(),
                inject_js: String::new(),
                enabled: true,
            },
            PluginManifest {
                id: "samarium-gemini-queue".to_string(),
                name: "Gemini Prompt Queue".to_string(),
                version: "1.0.0".to_string(),
                description: "Queue follow-up prompts on Gemini Web and auto-send each one as soon as Gemini finishes responding.".to_string(),
                permissions: vec!["dom:read".to_string(), "dom:write".to_string()],
                match_urls: vec!["*gemini.google.com*".to_string()],
                inject_css: r#"
#sm-gq-root{position:fixed;right:18px;bottom:18px;z-index:2147483647;font-family:'Segoe UI',system-ui,sans-serif;color:#e4e4e7;font-size:12.5px}
#sm-gq-fab{display:flex;align-items:center;gap:7px;background:#18181b;border:1px solid #3f3f46;color:#f4f4f5;border-radius:999px;padding:7px 13px;cursor:pointer;box-shadow:0 6px 22px rgba(0,0,0,.45);font-weight:600}
#sm-gq-fab:hover{background:#27272a;border-color:#6366f1}
#sm-gq-dot{width:8px;height:8px;border-radius:50%;background:#10b981;display:inline-block}
#sm-gq-panel{width:320px;background:#131316;border:1px solid #2e2e36;border-radius:12px;box-shadow:0 12px 36px rgba(0,0,0,.6);overflow:hidden;display:none;flex-direction:column}
#sm-gq-panel.open{display:flex}
#sm-gq-head{display:flex;align-items:center;justify-content:space-between;padding:10px 12px;background:#18181d;border-bottom:1px solid #27272f}
#sm-gq-title{font-weight:600;font-size:13px;display:flex;align-items:center;gap:6px}
#sm-gq-status{font-size:10.5px;padding:2px 7px;border-radius:999px;background:#27272a;color:#a1a1aa}
#sm-gq-body{padding:10px 12px;display:flex;flex-direction:column;gap:8px;max-height:360px}
#sm-gq-input{width:100%;box-sizing:border-box;min-height:54px;max-height:110px;resize:vertical;background:#0d0d10;color:#f4f4f5;border:1px solid #2e2e36;border-radius:8px;padding:8px;font-family:inherit;font-size:12px;outline:none}
#sm-gq-input:focus{border-color:#6366f1}
.sm-gq-row{display:flex;align-items:center;justify-content:space-between;gap:6px}
.sm-gq-btn{background:#27272a;color:#e4e4e7;border:1px solid #3f3f46;border-radius:7px;padding:5px 10px;cursor:pointer;font-size:11.5px;font-weight:500}
.sm-gq-btn:hover{background:#3f3f46}
.sm-gq-btn.primary{background:#4f46e5;border-color:#6366f1;color:#fff}
.sm-gq-btn.primary:hover{background:#4338ca}
#sm-gq-list{display:flex;flex-direction:column;gap:5px;overflow-y:auto;max-height:175px}
.sm-gq-item{display:flex;align-items:flex-start;gap:6px;background:#1c1c22;border:1px solid #2b2b34;border-radius:8px;padding:7px 8px}
.sm-gq-item-text{flex:1;word-break:break-word;line-height:1.35;color:#e4e4e7}
.sm-gq-mini{background:transparent;border:none;color:#a1a1aa;cursor:pointer;padding:1px 4px;border-radius:4px;font-size:11px}
.sm-gq-mini:hover{background:#2e2e38;color:#fff}
#sm-gq-empty{color:#71717a;font-size:11.5px;text-align:center;padding:8px 0}
"#.trim().to_string(),
                inject_js: r#"
(function(){
  if (window.__samariumGeminiQueueInstalled) return;
  window.__samariumGeminiQueueInstalled = true;

  var STORAGE_KEY = 'samarium_gemini_queue_v1';
  var queue = [];
  try { queue = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]'); } catch(e) { queue = []; }
  if (!Array.isArray(queue)) queue = [];

  var autoSend = true;
  var paused = false;
  var sendingLock = false;
  var wasBusy = false;
  var idleTicks = 0;

  function saveQueue() {
    try { localStorage.setItem(STORAGE_KEY, JSON.stringify(queue)); } catch(e) {}
  }

  function findEditor() {
    return document.querySelector('rich-textarea .ql-editor[contenteditable="true"]')
      || document.querySelector('div.ql-editor[contenteditable="true"]')
      || document.querySelector('[role="textbox"][contenteditable="true"]')
      || document.querySelector('textarea');
  }

  function isGenerating() {
    if (document.querySelector('button[aria-label*="Stop" i], button[mattooltip*="Stop" i]')) return true;
    if (document.querySelector('.stop-icon, mat-icon[data-mat-icon-name="stop"], mat-icon[fonticon="stop"]')) return true;
    if (document.querySelector('[aria-busy="true"]')) return true;
    var btns = document.querySelectorAll('button');
    for (var i = 0; i < btns.length; i++) {
      var lbl = ((btns[i].getAttribute('aria-label') || '') + ' ' + (btns[i].textContent || '')).toLowerCase();
      if (lbl.indexOf('stop response') !== -1 || lbl.indexOf('stop generating') !== -1) return true;
    }
    return false;
  }

  function findSendButton() {
    var direct = document.querySelector('button.send-button:not([disabled])')
      || document.querySelector('button[aria-label*="Send" i]:not([disabled])')
      || document.querySelector('button[data-test-id="send-button"]:not([disabled])');
    if (direct) return direct;
    var btns = document.querySelectorAll('button:not([disabled])');
    for (var i = 0; i < btns.length; i++) {
      var lbl = (btns[i].getAttribute('aria-label') || '').toLowerCase();
      if (lbl.indexOf('send') !== -1 || lbl.indexOf('submit') !== -1) return btns[i];
    }
    return null;
  }

  function sendPrompt(text) {
    var editor = findEditor();
    if (!editor) return false;
    sendingLock = true;
    editor.focus();
    if (editor.tagName === 'TEXTAREA') {
      editor.value = text;
      editor.dispatchEvent(new Event('input', { bubbles: true }));
    } else {
      try {
        document.execCommand('selectAll', false, null);
        document.execCommand('insertText', false, text);
      } catch(e) {
        editor.textContent = text;
      }
      editor.dispatchEvent(new InputEvent('input', { bubbles: true, data: text, inputType: 'insertText' }));
    }
    setTimeout(function() {
      var btn = findSendButton();
      if (btn) {
        btn.click();
      } else {
        editor.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }));
      }
      wasBusy = true;
      idleTicks = 0;
      setTimeout(function() { sendingLock = false; }, 1600);
    }, 220);
    return true;
  }

  function buildUI() {
    if (document.getElementById('sm-gq-root')) return;
    var root = document.createElement('div');
    root.id = 'sm-gq-root';
    root.innerHTML =
      '<button id="sm-gq-fab" title="Gemini Prompt Queue"><span id="sm-gq-dot"></span><span id="sm-gq-fab-lbl">Queue (0)</span></button>' +
      '<div id="sm-gq-panel">' +
        '<div id="sm-gq-head">' +
          '<span id="sm-gq-title">Prompt Queue <span id="sm-gq-status">Idle</span></span>' +
          '<div style="display:flex;gap:4px">' +
            '<button class="sm-gq-mini" id="sm-gq-pause" title="Pause/Resume auto-send">Pause</button>' +
            '<button class="sm-gq-mini" id="sm-gq-close" title="Minimize">×</button>' +
          '</div>' +
        '</div>' +
        '<div id="sm-gq-body">' +
          '<textarea id="sm-gq-input" placeholder="Add next prompt... (Ctrl+Enter to queue)"></textarea>' +
          '<div class="sm-gq-row">' +
            '<label style="display:flex;align-items:center;gap:5px;color:#a1a1aa;font-size:11.5px;cursor:pointer"><input type="checkbox" id="sm-gq-auto" checked /> Auto-send when done</label>' +
            '<button class="sm-gq-btn primary" id="sm-gq-add">+ Queue</button>' +
          '</div>' +
          '<div id="sm-gq-list"></div>' +
          '<div class="sm-gq-row">' +
            '<button class="sm-gq-btn" id="sm-gq-now">Send Next Now</button>' +
            '<button class="sm-gq-btn" id="sm-gq-clear">Clear</button>' +
          '</div>' +
        '</div>' +
      '</div>';
    document.body.appendChild(root);

    var fab = document.getElementById('sm-gq-fab');
    var panel = document.getElementById('sm-gq-panel');
    var input = document.getElementById('sm-gq-input');
    var addBtn = document.getElementById('sm-gq-add');
    var nowBtn = document.getElementById('sm-gq-now');
    var clearBtn = document.getElementById('sm-gq-clear');
    var closeBtn = document.getElementById('sm-gq-close');
    var pauseBtn = document.getElementById('sm-gq-pause');
    var autoChk = document.getElementById('sm-gq-auto');

    fab.onclick = function() {
      panel.classList.add('open');
      fab.style.display = 'none';
      input.focus();
    };
    closeBtn.onclick = function() {
      panel.classList.remove('open');
      fab.style.display = 'flex';
    };
    pauseBtn.onclick = function() {
      paused = !paused;
      pauseBtn.textContent = paused ? 'Resume' : 'Pause';
      render();
    };
    autoChk.onchange = function() {
      autoSend = !!autoChk.checked;
      render();
    };
    function addCurrent() {
      var val = (input.value || '').trim();
      if (!val) return;
      queue.push(val);
      input.value = '';
      saveQueue();
      render();
    }
    addBtn.onclick = addCurrent;
    input.addEventListener('keydown', function(e) {
      if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
        e.preventDefault();
        addCurrent();
      }
    });
    nowBtn.onclick = function() {
      if (queue.length === 0 || sendingLock) return;
      var next = queue.shift();
      saveQueue();
      render();
      sendPrompt(next);
    };
    clearBtn.onclick = function() {
      queue = [];
      saveQueue();
      render();
    };
    render();
  }

  function render() {
    var lbl = document.getElementById('sm-gq-fab-lbl');
    var dot = document.getElementById('sm-gq-dot');
    var status = document.getElementById('sm-gq-status');
    var list = document.getElementById('sm-gq-list');
    if (!lbl || !list) return;

    var busy = isGenerating();
    lbl.textContent = 'Queue (' + queue.length + ')';
    if (paused) {
      status.textContent = 'Paused';
      dot.style.background = '#f59e0b';
    } else if (busy) {
      status.textContent = 'Generating...';
      dot.style.background = '#6366f1';
    } else if (queue.length > 0 && autoSend) {
      status.textContent = 'Ready...';
      dot.style.background = '#10b981';
    } else {
      status.textContent = 'Idle';
      dot.style.background = '#10b981';
    }

    list.innerHTML = '';
    if (queue.length === 0) {
      var empty = document.createElement('div');
      empty.id = 'sm-gq-empty';
      empty.textContent = 'No queued prompts yet.';
      list.appendChild(empty);
      return;
    }
    queue.forEach(function(item, idx) {
      var row = document.createElement('div');
      row.className = 'sm-gq-item';
      var txt = document.createElement('div');
      txt.className = 'sm-gq-item-text';
      txt.textContent = (idx + 1) + '. ' + item;
      var del = document.createElement('button');
      del.className = 'sm-gq-mini';
      del.textContent = '×';
      del.title = 'Remove';
      del.onclick = function() {
        queue.splice(idx, 1);
        saveQueue();
        render();
      };
      row.appendChild(txt);
      row.appendChild(del);
      list.appendChild(row);
    });
  }

  setInterval(function() {
    if (!document.getElementById('sm-gq-root') && document.body) buildUI();
    var busy = isGenerating();
    if (busy) {
      wasBusy = true;
      idleTicks = 0;
    } else {
      idleTicks++;
      if (!paused && autoSend && !sendingLock && queue.length > 0 && idleTicks >= 3) {
        var next = queue.shift();
        saveQueue();
        render();
        sendPrompt(next);
        return;
      }
      if (idleTicks > 5) wasBusy = false;
    }
    render();
  }, 600);

  if (document.body) buildUI();
})();
"#.trim().to_string(),
                enabled: true,
            },
        ]
    }

    pub fn install_from_catalog(&mut self, id: &str) -> Result<bool, PluginError> {
        if let Some(manifest) = Self::builtin_catalog().into_iter().find(|p| p.id == id) {
            self.save_plugin(manifest)?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn matches_pattern(pattern: &str, url: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    if p.is_empty() || p == "*" || p == "*://*/*" {
        return true;
    }
    let u = url.to_ascii_lowercase();
    if let Some(suffix) = p.strip_prefix("*.") {
        u.contains(suffix)
    } else {
        u.contains(&p)
    }
}

fn default_plugins_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("dev", "Samarium", "SamariumBrowser") {
        proj.data_dir().join("plugins")
    } else {
        PathBuf::from("plugins")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_loads_and_toggles_plugins() {
        let dir = std::env::temp_dir().join("samarium_plugins_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut host = PluginHost::load_from_dir(dir.clone());
        assert_eq!(host.plugins.len(), 2);
        let active = host.matching_plugins("https://example.com");
        assert_eq!(active.len(), 1);
        host.toggle_plugin("samarium-dark-reader-lite");
        assert_eq!(host.matching_plugins("https://example.com").len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
