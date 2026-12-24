use boa_engine::object::ObjectInitializer;
use boa_engine::property::Attribute;
use boa_engine::{js_string, Context, JsArgs, JsValue, NativeFunction, Source};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsoleLevel {
    Log,
    Warn,
    Error,
    Result,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsConsoleEntry {
    pub level: ConsoleLevel,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct JsEvalOutput {
    pub value: String,
    pub error: Option<String>,
    pub console: Vec<JsConsoleEntry>,
    pub new_title: Option<String>,
    pub navigate_to: Option<String>,
    pub injected_css: Vec<String>,
}

/// Pure-Rust embedded JavaScript runtime powered by `boa_engine` with Samarium DOM bindings.
pub struct JsRuntime;

impl JsRuntime {
    pub fn eval_with_page(
        url: &str,
        title: &str,
        body_text: &str,
        code: &str,
    ) -> JsEvalOutput {
        let mut ctx = Context::default();
        // Watchdog execution limits so runaway loops or infinite recursion in page/user scripts
        // terminate cleanly with a runtime error instead of freezing a Samarium worker thread.
        ctx.runtime_limits_mut().set_loop_iteration_limit(200_000);
        ctx.runtime_limits_mut().set_recursion_limit(256);
        ctx.runtime_limits_mut().set_stack_size_limit(2048);

        let logs: Rc<RefCell<Vec<JsConsoleEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let new_title: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let navigate_to: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let injected_css: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

        // console.log / warn / error
        let make_logger = |level: ConsoleLevel, sink: Rc<RefCell<Vec<JsConsoleEntry>>>| {
            // SAFETY: single-threaded boa Context; captures only Rc<RefCell<...>> without JsValue GC refs
            unsafe {
                NativeFunction::from_closure(move |_this, args, ctx| {
                    let parts: Vec<String> = args
                        .iter()
                        .map(|v| {
                            v.to_string(ctx)
                                .map(|s| s.to_std_string_escaped())
                                .unwrap_or_else(|_| "<unprintable>".to_string())
                        })
                        .collect();
                    sink.borrow_mut().push(JsConsoleEntry {
                        level,
                        message: parts.join(" "),
                    });
                    Ok(JsValue::undefined())
                })
            }
        };

        let console_obj = ObjectInitializer::new(&mut ctx)
            .function(make_logger(ConsoleLevel::Log, logs.clone()), js_string!("log"), 1)
            .function(make_logger(ConsoleLevel::Warn, logs.clone()), js_string!("warn"), 1)
            .function(make_logger(ConsoleLevel::Error, logs.clone()), js_string!("error"), 1)
            .build();
        let _ = ctx.register_global_property(js_string!("console"), console_obj, Attribute::all());

        // document object
        let title_sink = new_title.clone();
        let set_title_fn = unsafe {
            NativeFunction::from_closure(move |_this, args, ctx| {
                let s = args
                    .get_or_undefined(0)
                    .to_string(ctx)?
                    .to_std_string_escaped();
                *title_sink.borrow_mut() = Some(s);
                Ok(JsValue::undefined())
            })
        };

        let css_sink = injected_css.clone();
        let inject_css_fn = unsafe {
            NativeFunction::from_closure(move |_this, args, ctx| {
                let s = args
                    .get_or_undefined(0)
                    .to_string(ctx)?
                    .to_std_string_escaped();
                css_sink.borrow_mut().push(s);
                Ok(JsValue::undefined())
            })
        };

        let noop_null_fn = unsafe {
            NativeFunction::from_closure(|_this, _args, _ctx| Ok(JsValue::null()))
        };
        let doc_obj = ObjectInitializer::new(&mut ctx)
            .property(js_string!("title"), js_string!(title), Attribute::all())
            .property(js_string!("URL"), js_string!(url), Attribute::READONLY)
            .property(
                js_string!("bodyText"),
                js_string!(body_text.chars().take(16_000).collect::<String>()),
                Attribute::READONLY,
            )
            .function(set_title_fn, js_string!("setTitle"), 1)
            .function(inject_css_fn, js_string!("injectCSS"), 1)
            .function(noop_null_fn.clone(), js_string!("getElementById"), 1)
            .function(noop_null_fn, js_string!("querySelector"), 1)
            .build();
        let _ = ctx.register_global_property(js_string!("document"), doc_obj, Attribute::all());

        // window & location & navigator objects
        let nav_sink = navigate_to.clone();
        let nav_fn = unsafe {
            NativeFunction::from_closure(move |_this, args, ctx| {
                let s = args
                    .get_or_undefined(0)
                    .to_string(ctx)?
                    .to_std_string_escaped();
                *nav_sink.borrow_mut() = Some(s);
                Ok(JsValue::undefined())
            })
        };

        let (protocol, hostname, pathname) = parse_location_parts(url);
        let loc_obj = ObjectInitializer::new(&mut ctx)
            .property(js_string!("href"), js_string!(url), Attribute::all())
            .property(js_string!("protocol"), js_string!(protocol), Attribute::READONLY)
            .property(js_string!("hostname"), js_string!(hostname), Attribute::READONLY)
            .property(js_string!("pathname"), js_string!(pathname), Attribute::READONLY)
            .build();
        let navigator_obj = ObjectInitializer::new(&mut ctx)
            .property(
                js_string!("userAgent"),
                js_string!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36"),
                Attribute::READONLY,
            )
            .property(js_string!("platform"), js_string!("Win32"), Attribute::READONLY)
            .property(js_string!("language"), js_string!("en-US"), Attribute::READONLY)
            .property(js_string!("webdriver"), false, Attribute::READONLY)
            .build();
        let _ = ctx.register_global_property(js_string!("navigator"), navigator_obj.clone(), Attribute::READONLY);
        let win_obj = ObjectInitializer::new(&mut ctx)
            .property(js_string!("location"), loc_obj, Attribute::all())
            .property(js_string!("navigator"), navigator_obj, Attribute::READONLY)
            .function(nav_fn, js_string!("navigate"), 1)
            .build();
        let _ = ctx.register_global_property(js_string!("window"), win_obj, Attribute::all());

        // samarium metadata object
        let samarium_obj = ObjectInitializer::new(&mut ctx)
            .property(js_string!("version"), js_string!(env!("CARGO_PKG_VERSION")), Attribute::READONLY)
            .property(js_string!("engine"), js_string!("boa_engine"), Attribute::READONLY)
            .build();
        let _ = ctx.register_global_property(js_string!("samarium"), samarium_obj, Attribute::READONLY);

        let mut output = JsEvalOutput::default();

        match ctx.eval(Source::from_bytes(code)) {
            Ok(val) => {
                output.value = val
                    .to_string(&mut ctx)
                    .map(|s| s.to_std_string_escaped())
                    .unwrap_or_else(|_| "undefined".to_string());
            }
            Err(err) => {
                let msg = err.to_string();
                logs.borrow_mut().push(JsConsoleEntry {
                    level: ConsoleLevel::Error,
                    message: msg.clone(),
                });
                output.error = Some(msg);
            }
        }

        output.console = logs.borrow().clone();
        output.new_title = new_title.borrow().clone();
        output.navigate_to = navigate_to.borrow().clone();
        output.injected_css = injected_css.borrow().clone();
        output
    }
}

fn parse_location_parts(raw: &str) -> (String, String, String) {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return (String::new(), String::new(), raw.to_string());
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let hostname = host_port.split(':').next().unwrap_or(host_port);
    (
        format!("{scheme}:"),
        hostname.to_string(),
        path.split(['?', '#']).next().unwrap_or("/").to_string(),
    )
}

/// Match a user-script or plugin pattern (e.g. `*`, `example.com`, `*.wikipedia.org`) against a URL.
pub fn matches_url_pattern(pattern: &str, url: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    if p.is_empty() || p == "*" || p == "*://*/*" {
        return true;
    }
    let u = url.to_ascii_lowercase();
    if let Some(suffix) = p.strip_prefix("*.") {
        return u.contains(suffix);
    }
    u.contains(&p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_js_with_dom_and_console_bindings() {
        let out = JsRuntime::eval_with_page(
            "https://example.com",
            "Example",
            "Hello world from Samarium",
            r#"
                console.log("Title is:", document.title);
                document.setTitle("Updated by JS");
                document.injectCSS("body { background: #111; }");
                2 + 40
            "#,
        );
        assert!(out.error.is_none());
        assert_eq!(out.value, "42");
        assert_eq!(out.new_title.as_deref(), Some("Updated by JS"));
        assert_eq!(out.injected_css.len(), 1);
        assert_eq!(out.console.len(), 1);
        assert_eq!(out.console[0].message, "Title is: Example");
    }

    #[test]
    fn matches_patterns() {
        assert!(matches_url_pattern("*", "https://example.com"));
        assert!(matches_url_pattern("*.wikipedia.org", "https://en.wikipedia.org/wiki/Rust"));
        assert!(!matches_url_pattern("github.com", "https://example.com"));
    }

    #[test]
    fn watchdog_stops_infinite_loop_cleanly() {
        let out = JsRuntime::eval_with_page(
            "https://example.com/test",
            "Loop Test",
            "",
            "while (true) {}",
        );
        assert!(out.error.is_some(), "infinite loop must terminate with runtime limit error");
    }
}
