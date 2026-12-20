#[path = "diagnostics.rs"]
mod diagnostics;
#[path = "stand.rs"]
mod stand;
#[path = "support.rs"]
mod support;
use crate::{catalog, files, profiles};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use vortallum_agent::{Approval, Store};
use vortallum_engine::Engine;

type Reply = Result<Value, String>;
pub type Output = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Default)]
struct Decision {
    pending: Option<String>,
    question: bool,
    once_only: bool,
    answer: Option<Value>,
}
// One slot per turn. Sealing the slot before taking the request prevents
// a late save from racing the worker's final check.
enum Deferred {
    Open,
    Pending { settings: Value, profiles: Value },
    Closed,
}

struct Run {
    id: String,
    chat: String,
    cancel: AtomicBool,
    decision: Mutex<Decision>,
    deferred: Mutex<Deferred>,
    wake: Condvar,
}
impl Run {
    fn cancel(&self) {
        let _d = self.decision.lock().unwrap();
        self.cancel.store(true, Ordering::Release);
        self.wake.notify_all();
    }
    fn answer(&self, call: &str, question: bool, value: Value) -> Reply {
        let mut d = self.decision.lock().unwrap();
        if self.cancel.load(Ordering::Acquire)
            || d.pending.as_deref() != Some(call)
            || d.question != question
            || d.answer.is_some()
            || (d.once_only && !value.is_boolean())
        {
            return Err("stale_decision".into());
        }
        d.answer = Some(value);
        self.wake.notify_all();
        Ok(Value::Null)
    }
    fn wait(&self, call: &str) -> Value {
        let mut d = self.decision.lock().unwrap();
        if d.pending.as_deref() != Some(call) {
            return Value::Null;
        }
        while !self.cancel.load(Ordering::Acquire) && d.answer.is_none() {
            d = self.wake.wait(d).unwrap()
        }
        d.pending = None;
        if self.cancel.load(Ordering::Acquire) {
            Value::Null
        } else {
            d.answer.take().unwrap_or_default()
        }
    }
}

struct Runtime {
    engine: Engine,
    settings: Value,
    last: Instant,
}
impl Runtime {
    fn stop(&mut self) {
        self.engine.stop();
        self.settings = Value::Null;
    }
    fn status(&self) -> Value {
        let mut v = if self.settings["engine"] == "demo" {
            json!({"state":"ready"})
        } else {
            self.engine.status()
        };
        for k in ["engine", "preset", "mode"] {
            if !self.settings.is_null() {
                v[k] = self.settings[k].clone()
            }
        }
        v
    }
}

pub struct Service {
    root: PathBuf,
    dir: PathBuf,
    store: Store,
    stand: Mutex<Option<Arc<stand::Stand>>>,
    runtime: Mutex<Runtime>,
    cached: Mutex<Value>,
    last_good: Mutex<Value>,
    last_failure: Mutex<Value>,
    report_preview: Mutex<Option<String>>,
    active: Mutex<Option<Arc<Run>>>,
    finished: Condvar,
    counter: AtomicU64,
    setup_required: AtomicBool,
    resetting: AtomicBool,
    help: AtomicBool,
    help_cancel: AtomicBool,
    log_error: Arc<AtomicBool>,
}

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    v[k].as_str().ok_or_else(|| format!("invalid_config: {k}"))
}

fn validate_workspace(settings: &Value) -> Result<(), String> {
    if let Some(path) = settings["workspace"].as_str() {
        let path = Path::new(path);
        if !path.is_dir()
            || path.parent().is_none()
            || path.canonicalize().as_deref().ok() != Some(path)
        {
            return Err("invalid_workspace".into());
        }
    }
    Ok(())
}

// Do not strand reset()/shutdown in a condvar wait if a worker unwinds.
// The active slot also serializes runtime recovery against the next request.
struct ActiveTurn<'a>(&'a Service);
impl Drop for ActiveTurn<'_> {
    fn drop(&mut self) {
        let service = self.0;
        if thread::panicking() {
            let mut rt = service.runtime.lock().unwrap_or_else(|e| e.into_inner());
            *rt = Runtime {
                engine: Engine::new(),
                settings: Value::Null,
                last: Instant::now(),
            };
            service.runtime.clear_poison();
        }
        let mut active = service.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = None;
        service.finished.notify_all();
    }
}

impl Service {
    pub fn open(root: PathBuf, dir: PathBuf) -> Result<Arc<Self>, String> {
        let store = Store::open(&dir.join("history.sqlite"))?;
        Ok(Arc::new(Self {
            root,
            dir,
            store,
            stand: Mutex::default(),
            runtime: Mutex::new(Runtime {
                engine: Engine::new(),
                settings: Value::Null,
                last: Instant::now(),
            }),
            last_good: Mutex::new(Value::Null),
            last_failure: Mutex::new(Value::Null),
            report_preview: Mutex::new(None),
            cached: Mutex::new(json!({"state":"empty"})),
            active: Mutex::new(None),
            finished: Condvar::new(),
            counter: AtomicU64::new(0),
            setup_required: AtomicBool::new(false),
            resetting: AtomicBool::new(false),
            help: AtomicBool::new(false),
            help_cancel: AtomicBool::new(false),
            log_error: Arc::default(),
        }))
    }

    pub fn desktop(root: PathBuf, dir: PathBuf) -> Result<Arc<Self>, String> {
        let svc = Self::open(root, dir)?;
        let required = if svc
            .dir
            .join("setup.json")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            crate::setup::state(&svc.root, &svc.dir)?["complete"] != true
        } else {
            svc.store.profiles()?.is_null() && svc.store.list_chats("")?[0].is_null()
        };
        svc.setup_required.store(required, Ordering::Release);
        Ok(svc)
    }
    pub fn restart_setup(&self) -> Result<(), String> {
        if !self.setup_required.load(Ordering::Acquire) {
            let data = self.bootstrap()?;
            crate::setup::restart(&self.root, &self.dir, &data["chat"]["settings"])?;
            self.setup_required.store(true, Ordering::Release);
        }
        Ok(())
    }
    fn finish_setup(&self, args: &Value) -> Reply {
        let final_state = crate::setup::finish(&self.root, &self.dir, args, |s| {
            let initial = self.bootstrap()?;
            let defaults = &initial["defaults"];
            let presets = catalog::presets(&self.root);
            let mut p = initial["profiles"].clone();
            for key in ["models_root", "theme", "locale"] {
                p["common"][key] = s[key].clone();
            }
            let id = field(s, "preset")?;
            let mut selected = initial["chat"]["settings"].clone();
            selected["preset"] = json!(id);
            let inherited = profiles::effective(defaults, &selected, &p, &presets);
            for key in [
                "engine",
                "mode",
                "gpu_id",
                "vram_target_mib",
                "reserve_mib",
                "ram_limit_mib",
                "context",
                "max_tokens",
                "threads",
                "threads_auto",
            ] {
                if inherited[key] != s[key]
                    || (matches!(key, "threads" | "threads_auto")
                        && inherited["threads_auto"] != s["threads_auto"])
                {
                    p["overrides"][id][key] = s[key].clone();
                }
            }
            profiles::validate(defaults, &p, &presets)?;
            let settings = profiles::effective(defaults, &selected, &p, &presets);
            self.store
                .save_profiles(field(&initial["chat"], "id")?, settings, p)?;
            Ok(())
        })?;
        self.setup_required.store(false, Ordering::Release);
        Ok(final_state)
    }
    fn remember(&self, id: &str) -> Result<(), String> {
        let file = tempfile::NamedTempFile::new_in(&self.dir).map_err(|e| e.to_string())?;
        fs::write(file.path(), id).map_err(|e| e.to_string())?;
        file.persist(self.dir.join("active"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn create(&self, title: Option<&str>, settings: &Value) -> Reply {
        catalog::validate(settings)?;
        let id = Uuid::new_v4().to_string();
        let ru = settings["locale"] == "ru"
            || settings["locale"] == "system"
                && std::env::var("LANG").unwrap_or_default().starts_with("ru");
        self.store.create_chat(
            &id,
            title.unwrap_or(if ru {
                "Новый диалог"
            } else {
                "New chat"
            }),
        )?;
        let mut settings = settings.clone();
        settings["policy"] = json!("ask_each");
        let chat = self.store.edit_chat(&id, json!({"settings":settings}))?;
        self.remember(&id)?;
        Ok(chat)
    }
    fn resolve(&self, base: &Value) -> Reply {
        let p = self.store.profiles()?;
        if p.is_null() {
            return Ok(base.clone());
        }
        Ok(profiles::effective(
            &catalog::defaults(&self.root),
            base,
            &p,
            &catalog::presets(&self.root),
        ))
    }
    fn bootstrap(&self) -> Reply {
        let defaults = catalog::defaults(&self.root);
        let presets = catalog::presets(&self.root);
        let chats = self.store.list_chats("")?;
        let last = fs::read_to_string(self.dir.join("active")).ok();
        let mut chat = if let Some(first) = chats[0]["id"].as_str() {
            let id = last
                .as_deref()
                .filter(|v| chats.as_array().unwrap().iter().any(|c| c["id"] == *v))
                .unwrap_or(first);
            self.store.read_chat(id)?
        } else {
            self.create(None, &defaults)?
        };
        let mut p = self.store.profiles()?;
        if p.is_null() {
            p = profiles::initial(&defaults, &chat["settings"], &chats, &presets);
            let resolved = profiles::effective(&defaults, &chat["settings"], &p, &presets);
            p = self.store.save_profiles(field(&chat, "id")?, resolved, p)?["profiles"].take();
        }
        p = profiles::with_defaults(p, &defaults);
        chat["settings"] = profiles::effective(&defaults, &chat["settings"], &p, &presets);
        let scan = catalog::scan(&self.root, field(&chat["settings"], "models_root")?);
        let (models, models_error) = match scan {
            Ok(models) => (models, None),
            Err(error) => (vec![], Some(error)),
        };
        let chats = if chats[0].is_null() {
            self.store.list_chats("")?
        } else {
            chats
        };
        Ok(
            json!({"chats":chats,"chat":chat,"models":models,"models_error":models_error,"presets":presets,"defaults":defaults,"status":self.status(),"profiles":p,"tool_names":vortallum_agent::tool_names()}),
        )
    }

    pub fn api(self: &Arc<Self>, op: &str, args: Value, output: Output) -> Reply {
        if self.setup_required.load(Ordering::Acquire) {
            match op {
                "bootstrap" => {
                    return Ok(json!({"setup":crate::setup::state(&self.root,&self.dir)?}))
                }
                "setup_state" => return crate::setup::state(&self.root, &self.dir),
                "setup_save" => return crate::setup::save(&self.root, &self.dir, &args),
                "setup_check" => return crate::setup::check(&self.root, &self.dir, &args),
                "setup_finish" => return self.finish_setup(&args),
                "pick_server" | "pick_folder" | "hardware" | "estimate_memory" => {}
                _ => return Err("setup_incomplete".into()),
            }
        }
        let id = || field(&args, "id");
        match op {
            "bootstrap" => self.bootstrap(),
            "comparison_resources"
            | "respond_comparison"
            | "preview_comparison"
            | "start_comparison"
            | "read_comparison"
            | "list_comparisons"
            | "cancel_comparison"
            | "select_comparison_result"
            | "delete_comparison"
            | "save_comparison_profile"
            | "list_comparison_profiles"
            | "delete_comparison_profile" => self.stand_api(op, &args, output),
            "restart_setup" => {
                let active = self.active.lock().unwrap();
                if active.is_some()
                    || self.help.load(Ordering::Acquire)
                    || self.resetting.load(Ordering::Acquire)
                {
                    return Err("busy".into());
                }
                self.restart_setup()?;
                self.runtime.lock().unwrap().stop();
                Ok(Value::Null)
            }
            "diagnostic_report" => self.diagnostics(),
            "save_diagnostic_report" => self.save_report(&args),
            "help_me" => self.help_me(&args),
            "cancel_help" => {
                self.help_cancel.store(true, Ordering::Release);
                Ok(Value::Null)
            }
            "open_logs" => crate::skills::open(
                crate::journal::folder(&self.dir)?
                    .to_str()
                    .ok_or("invalid_path")?,
            ),
            "log_path" => Ok(json!(self.dir.join("logs"))),
            "hardware" => Ok(crate::hardware::snapshot()),
            "estimate_memory" => Ok(crate::hardware::estimate(
                args["bytes"].as_u64().ok_or("invalid_config")?,
                args["projector_bytes"].as_u64().unwrap_or(0),
                &args["settings"],
                &args["hardware"],
            )),
            "last_working_profile" => Ok(self.last_good.lock().unwrap().clone()),
            "tool_grants" => self.store.tool_grants(id()?),
            "revoke_tool_grants" => {
                self.store
                    .revoke_tool_grants(id()?, field(&args, "name")?)?;
                Ok(Value::Null)
            }
            "tool_diagnostics" => crate::toolbox::diagnostics(
                &args,
                crate::vision::available(&self.root, &args["settings"]),
            ),
            "enabled_skills" => crate::skills::suggestions(&self.store.profiles()?["skills"]),
            "scan_skills" => crate::skills::scan(&args["roots"]),
            "open_folder" => crate::skills::open(field(&args, "path")?),
            "list_chats" => self
                .store
                .list_chats(args["query"].as_str().unwrap_or_default()),
            "flag_chat" => self.store.flag_chat(
                id()?,
                field(&args, "flag")?,
                args["value"].as_bool().ok_or("invalid_flag")?,
            ),
            "preview_delete" | "delete_chat" => {
                let active = self.active.lock().unwrap();
                if active.as_ref().is_some_and(|r| args["id"] == r.chat) {
                    return Err("busy".into());
                }
                if op == "preview_delete" {
                    self.store.preview_delete(id()?)
                } else {
                    self.store.delete_chat(id()?, field(&args, "token")?)
                }
            }
            "create_chat" => self.create(args["title"].as_str(), &self.resolve(&args["settings"])?),
            "read_chat" => {
                let mut chat = self.store.read_chat(id()?)?;
                chat["settings"] = self.resolve(&chat["settings"])?;
                if args["background"] != true {
                    self.remember(id()?)?;
                }
                Ok(chat)
            }
            "edit_chat" | "save_profiles" => {
                let save = op == "save_profiles";
                let mut proposed = args["profiles"].clone();
                let patch = if save {
                    let defaults = catalog::defaults(&self.root);
                    let presets = catalog::presets(&self.root);
                    proposed = profiles::with_defaults(proposed, &defaults);
                    let p = &proposed;
                    profiles::validate(&defaults, p, &presets)?;
                    let settings = profiles::effective(&defaults, &args["settings"], p, &presets);
                    json!({"settings":settings})
                } else {
                    args["patch"].clone()
                };
                if let Some(s) = patch.get("settings") {
                    catalog::validate(s)?;
                    validate_workspace(s)?;
                    let active = self.active.lock().unwrap();
                    if self.help.load(Ordering::Acquire) {
                        return Err("busy".into());
                    }
                    if save && args.get("after_run_id").is_some() {
                        let after = field(&args, "after_run_id")?;
                        let run = active
                            .as_ref()
                            .filter(|r| r.id == after && args["id"] == r.chat)
                            .ok_or("stale_decision")?;
                        if self.resetting.load(Ordering::Acquire)
                            || run.cancel.load(Ordering::Acquire)
                        {
                            return Err("cancelled".into());
                        }
                        let mut slot = run.deferred.lock().unwrap();
                        if !matches!(*slot, Deferred::Open) {
                            return Err("busy".into());
                        }
                        self.check_revision(&proposed)?;
                        let receipt =
                            json!({"deferred":true,"run_id":after,"revision":proposed["revision"]});
                        *slot = Deferred::Pending {
                            settings: s.clone(),
                            profiles: proposed,
                        };
                        return Ok(receipt);
                    }
                    if active
                        .as_ref()
                        .is_some_and(|r| save || args["id"] == r.chat)
                    {
                        return Err("busy".into());
                    }
                    // A chat can be opened while the previous chat's model
                    // stays resident. Only unload it for its own load changes
                    // or when switching away from its preset in this chat.
                    let mut runtime = active.is_none().then(|| self.runtime.lock().unwrap());
                    let mut unload = false;
                    if let Some(rt) = runtime.as_ref().filter(|rt| !rt.settings.is_null()) {
                        let preset = &rt.settings["preset"];
                        if preset == &s["preset"]
                            || preset == &self.store.chat_settings(id()?)?["preset"]
                        {
                            unload = profiles::reload_changed(&rt.settings, s);
                        } else if save {
                            let next = profiles::effective(
                                &catalog::defaults(&self.root),
                                &rt.settings,
                                &proposed,
                                &catalog::presets(&self.root),
                            );
                            unload = profiles::reload_changed(&rt.settings, &next);
                        }
                    }
                    let saved = if save {
                        self.store.save_profiles(id()?, s.clone(), proposed)?
                    } else {
                        self.store.edit_chat(id()?, patch.clone())?
                    };
                    if let Some(rt) = runtime.as_mut() {
                        if unload {
                            rt.stop();
                        } else if !rt.settings.is_null() {
                            rt.settings["idle_seconds"] = s["idle_seconds"].clone();
                        }
                    }
                    return Ok(saved);
                }
                self.store.edit_chat(id()?, patch)
            }
            "check_workspace" => {
                let path = field(&args, "workspace")?;
                validate_workspace(&args)?;
                std::fs::read_dir(path).map_err(|_| "invalid_workspace")?;
                Ok(Value::Null)
            }
            "scan_models" => Ok(json!(catalog::scan(&self.root, field(&args, "root")?)?)),
            "status" => {
                let mut v = self.status();
                if self.log_error.swap(false, Ordering::AcqRel) {
                    v["log_error"] = json!(true)
                }
                Ok(v)
            }
            "load_model" | "send_message" => self.start(args, op == "load_model", output),
            "unload_model" => {
                let active = self.active.lock().unwrap();
                if active.is_some() || self.help.load(Ordering::Acquire) {
                    return Err("busy".into());
                }
                self.runtime.lock().unwrap().stop();
                Ok(Value::Null)
            }
            "cancel_run" | "decide_tool" | "answer_question" => {
                let active = self.active.lock().unwrap();
                let run = active
                    .as_ref()
                    .filter(|r| !r.chat.is_empty() && args["run_id"] == r.id)
                    .ok_or("stale_decision")?;
                if op == "cancel_run" {
                    run.cancel();
                    Ok(Value::Null)
                } else if op == "answer_question" {
                    let value = args.get("answer").ok_or("invalid_answer")?;
                    if !value.is_null()
                        && !value.as_str().is_some_and(|v| {
                            !v.trim().is_empty() && v.len() <= 65536 && !v.contains('\0')
                        })
                    {
                        return Err("invalid_answer".into());
                    }
                    run.answer(field(&args, "call_id")?, true, value.clone())
                } else {
                    let allow = args["allow"].as_bool().ok_or("invalid_config: allow")?;
                    let flag = |name: &str| match args.get(name) {
                        None => Ok(false),
                        Some(Value::Bool(v)) => Ok(*v),
                        _ => Err(format!("invalid_config: {name}")),
                    };
                    let choice = match (allow, flag("always")?, flag("full_chat")?) {
                        (_, false, false) => json!(allow),
                        (true, true, false) => json!("always"),
                        (true, false, true) => json!("full_chat"),
                        _ => return Err("invalid_config: approval".into()),
                    };
                    run.answer(field(&args, "call_id")?, false, choice)
                }
            }
            "pick_server" | "pick_folder" | "pick_attachments" | "pick_history" => {
                let purpose = match op {
                    "pick_server" => "server",
                    "pick_attachments" => "attachments",
                    "pick_folder" if args["purpose"] == "attachments" => "attachment_folder",
                    "pick_folder" => "folder",
                    _ => match field(&args, "purpose")? {
                        "import" => "import",
                        "markdown" => "markdown",
                        "json" => "json",
                        _ => return Err("invalid_format".into()),
                    },
                };
                let record = self.dir.join(format!("last-{purpose}"));
                let prev = fs::read_to_string(&record).ok();
                let picked = files::pick(purpose, prev.as_deref())?;
                if let Some(path) = picked.as_str().or_else(|| picked[0].as_str()) {
                    if let Some(parent) = Path::new(path).parent() {
                        let _ = fs::write(record, parent.as_os_str().as_encoded_bytes());
                    }
                }
                Ok(picked)
            }
            "preview_attachments" => files::preview(&args["paths"]),
            "stage_attachment" | "remove_attachment" => {
                let chat = id()?;
                let uploads = if op == "stage_attachment" {
                    Some(files::uploads(&args["files"])?)
                } else {
                    None
                };
                let active = self.active.lock().unwrap();
                if active.as_ref().is_some_and(|r| r.chat == chat) {
                    return Err("busy".into());
                }
                if let Some(files) = uploads {
                    self.store.stage_attachments(chat, files)
                } else {
                    self.store
                        .remove_attachment(chat, field(&args, "attachment_id")?)
                }
            }
            "preview_import" | "import_history" => {
                let (source, hash) = files::load_history(field(&args, "path")?)?;
                let commit = op == "import_history";
                if commit && args["hash"] != hash {
                    return Err("file_changed".into());
                }
                let mut settings = self.resolve(&catalog::defaults(&self.root))?;
                settings["agent"] = json!(false);
                settings["workspace"] = Value::Null;
                settings["policy"] = json!("ask_each");
                let mut summary = self.store.import_history(&source, &settings, commit)?;
                summary["hash"] = json!(hash);
                Ok(summary)
            }
            "preview_export" | "export_chat" => {
                let format = field(&args, "format")?;
                let body = self.store.export_chat(id()?, format)?;
                files::export(
                    field(&args, "path")?,
                    format,
                    &body,
                    (op == "export_chat").then_some(&args["preview"]),
                )
            }
            _ => Err("unsupported_capability".into()),
        }
    }

    fn status(&self) -> Value {
        if let Ok(rt) = self.runtime.try_lock() {
            let v = rt.status();
            *self.cached.lock().unwrap() = v.clone();
            return v;
        }
        self.cached.lock().unwrap().clone()
    }

    fn start(self: &Arc<Self>, args: Value, load: bool, output: Output) -> Reply {
        let chat = field(&args, "id")?.to_owned();
        let settings = &args["settings"];
        catalog::validate(settings)?;
        let id = if load {
            Uuid::new_v4().to_string()
        } else {
            if field(&args, "text")?.trim().is_empty() {
                return Err("empty_message".into());
            }
            field(&args, "run_id")?.to_string()
        };
        if id.len() > 128 || id.is_empty() {
            return Err("invalid_run".into());
        }
        let mut active = self.active.lock().unwrap();
        if active.is_some()
            || self.setup_required.load(Ordering::Acquire)
            || self.help.load(Ordering::Acquire)
            || self.resetting.load(Ordering::Acquire)
        {
            return Err("busy".into());
        }
        // A send request cannot silently raise the access level or carry it to another folder.
        let saved = self.store.chat_settings(&chat)?;
        if matches!(
            settings["policy"].as_str(),
            Some("approve" | "full" | "host")
        ) && (settings["policy"] != saved["policy"]
            || settings["workspace"] != saved["workspace"])
        {
            return Err("settings_conflict".into());
        }
        let run = Arc::new(Run {
            id: id.clone(),
            chat,
            cancel: AtomicBool::new(false),
            decision: Mutex::default(),
            deferred: Mutex::new(if load {
                Deferred::Closed
            } else {
                Deferred::Open
            }),
            wake: Condvar::new(),
        });
        *active = Some(run.clone());
        let this = self.clone();
        let initial_policy = settings["policy"].clone();
        let initial_workspace = settings["workspace"].clone();
        let generation = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let worker = thread::Builder::new().name("chat".into()).spawn(move || {
            let slot = ActiveTurn(&this);
            let log = this.log(json!(run.chat), run.id.clone());
            let mut seq = 0u64;
            let mut emit = |kind: &str, payload: Value| {
                if kind == "tool.decided" && payload["decision"] == "allow_all" {
                    // A previously queued preference edit must not undo the
                    // new decision or transfer it to a different directory.
                    if let Deferred::Pending { settings, .. } = &mut *run.deferred.lock().unwrap() {
                        if settings["workspace"] == initial_workspace && settings["policy"] == initial_policy {
                            settings["policy"] = json!("full");
                        }
                    }
                }
                if (kind == "tool.requested" && payload["auto"] != true)
                    || kind == "question.requested"
                {
                    *run.decision.lock().unwrap() = Decision {
                        pending: payload["call_id"].as_str().map(String::from),
                        question: kind == "question.requested",
                        once_only: payload["risk"].is_string(),
                        answer: None,
                    };
                }
                if kind == "model.state" || kind == "metrics.sample" {
                    let mut cached = this.cached.lock().unwrap();
                    if let (Some(a), Some(b)) = (cached.as_object_mut(), payload.as_object()) {
                        a.extend(b.clone())
                    }
                }
                seq += 1;
                let data = json!({"v":1,"seq":seq,"generation":generation,"session_id":run.chat,"run_id":run.id,"kind":kind,"payload":payload});
                log.write(kind, &data);
                output(data);
            };
            let start = Instant::now();
            emit("run.started", json!({}));
            if log.trace() && !load {
                if let Ok(chat) = this.store.read_chat(&run.chat) {
                    log.record("history",&json!({"messages":chat["messages"],"input":args["text"],"system":args["settings"]["system"]}));
                }
            }
            let result = this.execute(&run, args, load, &log, &mut emit);
            let status = match &result {
                Ok(()) => "completed",
                Err(e) if e == "cancelled" || run.cancel.load(Ordering::Acquire) => "cancelled",
                _ => "failed",
            };
            if let Some(decision) = this.finish_deferred(&run, result.is_ok(), |settings| {
                this.prepare(settings, false, &run.cancel, &mut emit)
            }) {
                match decision {
                    Ok(saved) => emit("settings.applied", saved),
                    Err(error) => emit("settings.failed", json!({"error":error})),
                }
            }
            if status == "failed" {
                let info = json!({"error":result.as_ref().err()});
                *this.last_failure.lock().unwrap() =
                    crate::journal::summary(&Value::Null, &info)["error_code"].clone();
            }
            drop(slot);
            emit(
                "run.finished",
                json!({"status":status,"duration_ms":start.elapsed().as_millis(),"error":result.err().filter(|_| status=="failed")}),
            );
        });
        if worker.is_err() {
            *active = None;
            self.finished.notify_all();
            return Err("worker_unavailable".into());
        }
        Ok(json!({"run_id":id}))
    }
    fn check_revision(&self, proposed: &Value) -> Result<(), String> {
        let current = self.store.profiles()?;
        if !proposed["revision"].is_u64() || proposed["revision"] != current["revision"] {
            return Err("settings_conflict".into());
        }
        Ok(())
    }

    fn finish_deferred(
        &self,
        run: &Run,
        completed: bool,
        reload: impl FnOnce(&Value) -> Result<(), String>,
    ) -> Option<Reply> {
        let pending = std::mem::replace(&mut *run.deferred.lock().unwrap(), Deferred::Closed);
        let Deferred::Pending { settings, profiles } = pending else {
            return None;
        };
        Some((|| {
            if run.cancel.load(Ordering::Acquire) || self.resetting.load(Ordering::Acquire) {
                return Err("cancelled".into());
            }
            if !completed {
                return Err("run_failed".into());
            }
            self.check_revision(&profiles)?;
            validate_workspace(&settings)?;
            let previous = self.runtime.lock().unwrap().settings.clone();
            let should_load = !previous.is_null()
                && previous["engine"] != "demo"
                && settings["engine"] != "demo"
                && profiles::reload_changed(&previous, &settings);
            if should_load {
                // Keep active occupied during the single reload. A failed
                // profile never replaces the last saved configuration.
                reload(&settings)?;
            }
            let saved = {
                // Linearize the final commit against cancellation.
                let _guard = run.decision.lock().unwrap();
                if run.cancel.load(Ordering::Acquire) || self.resetting.load(Ordering::Acquire) {
                    Err("cancelled".into())
                } else {
                    self.store
                        .save_profiles(&run.chat, settings.clone(), profiles)
                }
            };
            let mut rt = self.runtime.lock().unwrap();
            if saved.is_err() {
                if should_load {
                    rt.stop();
                }
            } else if settings["engine"] == "demo" {
                rt.stop();
                rt.settings = settings;
            } else if previous["engine"] == "demo" {
                rt.stop();
            } else if !rt.settings.is_null() {
                rt.settings = settings;
            }
            saved
        })())
    }

    fn prepare(
        &self,
        s: &Value,
        media: bool,
        cancel: &AtomicBool,
        notify: &mut dyn FnMut(&str, Value),
    ) -> Result<(), String> {
        let demo = s["engine"] == "demo";
        let profile = if demo {
            Value::Null
        } else {
            let profile = catalog::profile(
                &self.root,
                s,
                crate::setup::server(&self.dir, field(s, "engine")?, field(s, "mode")?)?,
            )?;
            if media && !profile["mmproj"].is_string() {
                return Err("projector_missing".into());
            }
            profile
        };
        let mut rt = self.runtime.lock().unwrap();
        if demo {
            rt.stop();
            notify("model.state", json!({"state":"ready"}));
        } else {
            *self.cached.lock().unwrap() = json!({"state":"loading","engine":s["engine"],"preset":s["preset"],"mode":s["mode"]});
            if let Err(e) = rt.engine.load(&profile, cancel, notify) {
                if rt.engine.status()["state"] != "error" {
                    rt.stop()
                } else {
                    rt.settings = Value::Null;
                }
                let mut status = rt.status();
                if !cancel.load(Ordering::Acquire) {
                    status["state"] = json!("error");
                    status["error"] = json!(e)
                }
                *self.cached.lock().unwrap() = status.clone();
                notify("model.state", status);
                return Err(e);
            }
        }
        rt.settings = s.clone();
        if !demo {
            let mut last = json!({});
            for key in [
                "preset",
                "engine",
                "mode",
                "models_root",
                "context",
                "max_tokens",
                "threads",
                "threads_auto",
                "gpu_id",
                "vram_target_mib",
                "reserve_mib",
                "ram_limit_mib",
                "gpu_layers",
                "ram_expert_mib",
                "gpu_expert_mib",
                "moe_stream",
            ] {
                last[key] = s[key].clone();
            }
            *self.last_good.lock().unwrap() = last;
        }
        rt.last = Instant::now();
        *self.cached.lock().unwrap() = rt.status();
        Ok(())
    }

    fn execute(
        &self,
        run: &Run,
        args: Value,
        load: bool,
        log: &support::Log,
        emit: &mut dyn FnMut(&str, Value),
    ) -> Result<(), String> {
        let s = &args["settings"];
        let demo = s["engine"] == "demo";
        let cancel = &run.cancel;
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        if load {
            self.store.edit_chat(&run.chat, json!({"settings":s}))?;
        }
        if load || demo {
            self.prepare(s, false, cancel, emit)?;
        }
        if load {
            return Ok(());
        }
        let mut prepared = false;
        let vision = crate::vision::available(&self.root, s);
        let profiles = self.store.profiles()?;
        let instructions = crate::skills::instructions(&profiles["skills"], field(&args, "text")?)?;
        let request = json!({"vision":vision,"report_rounds":true,"skill_instructions":instructions,"tools_catalog":profiles["tools_catalog"],"session_id":run.chat,"run_id":run.id,"text":args["text"],"attachment_ids":args.get("attachment_ids").cloned().unwrap_or_else(||json!([])),"workspace":s["workspace"],"agent":s["agent"],"settings":s});
        let mut generate = |body: Value, notify: &mut dyn FnMut(&str, Value)| {
            let media = vortallum_engine::has_images(&body);
            if media && !vision {
                return Err("vision_unavailable".into());
            }
            if !prepared {
                self.prepare(s, media, cancel, notify)?;
                prepared = true;
            }
            let mut rt = self.runtime.lock().unwrap();
            let status = rt.status();
            if s["mode"] == "hybrid"
                && status["vram_mib"]
                    .as_u64()
                    .is_some_and(|n| n > s["vram_target_mib"].as_u64().unwrap())
            {
                return Err("out_of_memory: VRAM target exceeded".into());
            }
            log.attach(&mut rt.engine);
            let result = rt.engine.generate(body, cancel, notify);
            rt.engine.set_trace(None);
            result
        };
        let result = self.store.run_with_approval(
            request,
            cancel,
            emit,
            &mut |call| match run.wait(call) {
                Value::Bool(true) => Approval::Once,
                Value::String(s) if s == "always" => Approval::Always,
                Value::String(s) if s == "full_chat" => Approval::FullChat,
                _ => Approval::Deny,
            },
            if demo { None } else { Some(&mut generate) },
            &mut |call| run.wait(call).as_str().map(String::from),
        );
        self.runtime.lock().unwrap().last = Instant::now();
        result
    }
    pub fn idle(&self) {
        let active = self.active.lock().unwrap();
        if active.is_none() && !self.help.load(Ordering::Acquire) {
            let mut rt = self.runtime.lock().unwrap();
            let timeout = rt.settings["idle_seconds"].as_u64().unwrap_or(0);
            if timeout > 0 && rt.last.elapsed() >= Duration::from_secs(timeout) {
                rt.stop()
            }
        }
    }
    pub fn reset(&self, closing: bool) {
        self.resetting.store(true, Ordering::Release);
        self.cancel_stand();
        let mut a = self.active.lock().unwrap();
        self.help_cancel.store(true, Ordering::Release);
        if let Some(run) = a.as_ref() {
            run.cancel()
        }
        while a.is_some() {
            a = self.finished.wait(a).unwrap()
        }
        self.runtime.lock().unwrap().stop();
        if !closing {
            self.resetting.store(false, Ordering::Release)
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod settings_tests;
