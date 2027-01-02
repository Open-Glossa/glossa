//! The plugin engine: one QuickJS runtime for one plugin. It runs the plugin's JavaScript under time,
//! stack and memory limits. Everything the `glossa` object can do is a function of the Go host, called
//! back through `HostFn`, so permissions and the library stay in Go (internal/plugin).
//!
//! A runtime is used by one thread at a time (Go gives each plugin its own goroutine). Only
//! `interrupt` may be called from another thread.
use rquickjs::{
    Coerced, Context, Ctx, Error, Exception, Function, Object, Persistent, Promise, Result,
    Runtime, Value, context::EvalOptions, function::Rest,
};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// The host function: which one (its place in the list given to `Js::new`, or `REGISTER` or `DONE`),
/// and the call, from which it reads arguments and to which it gives a result.
pub type HostFn = unsafe extern "C" fn(data: usize, function: i32, call: *mut Call);

/// `glossa.register` was called: the one argument lists the handlers' names.
pub const REGISTER: i32 = -1;
/// A handler call ended: the arguments are its number, whether it succeeded, and the outcome.
pub const DONE: i32 = -2;

/// In the web version the browser's own stack can run out first, so a plugin gets less of it. Where it
/// still does (JSON of deeply nested values), the plugin's instance is lost and only it stops.
const MAX_STACK: usize = if cfg!(target_os = "wasi") {
    128 << 10
} else {
    512 << 10
};
const MAX_MEMORY: usize = 512 << 20;

#[derive(Deserialize)]
struct Spec {
    /// Plain values of the glossa object (version, pluginId).
    consts: Map<String, Json>,
    /// Functions, as "name", "part.name" (both on glossa) or "console.name".
    funcs: Vec<String>,
    /// How long one run may take, in milliseconds, when the host cannot interrupt it itself
    /// (the web version has one thread). 0 leaves it to `interrupt`.
    #[serde(default)]
    step_ms: u64,
}

/// What the host function gives back.
#[derive(Default)]
pub enum Outcome {
    #[default]
    Undefined,
    Value(Json),
    /// A promise that `settle` with this number settles.
    Promise(u32),
    /// A promise already rejected.
    Rejected(Fault),
    Throw(Fault),
    TypeError(Fault),
    /// Throw on what reading an argument threw.
    Rethrow,
}

/// A JavaScript error, as it crosses between the two languages.
#[derive(Default, Debug, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct Fault {
    pub msg: String,
    pub stack: String,
    pub plain: bool,
    pub code: String,
}

/// One call of a host function, alive while the host function runs.
pub struct Call {
    ctx: std::ptr::NonNull<rquickjs::qjs::JSContext>,
    args: *const (),
    count: usize,
    pub outcome: Outcome,
    thrown: Option<Persistent<Value<'static>>>,
}

impl Call {
    pub fn argc(&self) -> usize {
        self.count
    }

    fn with<'js, T>(&'js self, f: impl FnOnce(&Ctx<'js>, Option<&Value<'js>>) -> T, i: usize) -> T {
        // SAFETY: a Call only exists while `invoke` is on the stack, which owns both the context
        // and the argument list the pointers refer to.
        let ctx = unsafe { Ctx::from_raw(self.ctx) };
        let args =
            unsafe { std::slice::from_raw_parts(self.args as *const Value<'js>, self.count) };
        f(&ctx, args.get(i))
    }

    /// 0 for undefined (or not given), 1 for null, 2 for anything else.
    pub fn arg_type(&self, i: usize) -> i32 {
        self.with(
            |_, v| match v {
                None => 0,
                Some(v) if v.is_undefined() => 0,
                Some(v) if v.is_null() => 1,
                Some(_) => 2,
            },
            i,
        )
    }

    pub fn arg_truthy(&self, i: usize) -> bool {
        self.with(
            |_, v| v.is_some_and(|v| v.get::<Coerced<bool>>().is_ok_and(|b| b.0)),
            i,
        )
    }

    /// The argument as JSON text: `JSON.stringify(String(v))` when `as_string`, and otherwise
    /// `JSON.stringify(v)` ("null" for what JSON has no form for). Strings always cross as JSON,
    /// which keeps a lone surrogate from being an error. None means the plugin's code threw.
    pub fn arg_json(&mut self, i: usize, as_string: bool) -> Option<String> {
        let got = self.with(
            |ctx, v| {
                let v = v
                    .cloned()
                    .unwrap_or_else(|| Value::new_undefined(ctx.clone()));
                let v = if as_string { to_string(ctx, v) } else { Ok(v) };
                v.and_then(|v| stringify(ctx, v))
                    .map_err(|_| Persistent::save(ctx, ctx.catch()))
            },
            i,
        );
        got.map_err(|e| self.thrown = Some(e)).ok()
    }
}

/// `String(v)`, which unlike plain coercion also accepts a symbol.
fn to_string<'js>(ctx: &Ctx<'js>, v: Value<'js>) -> Result<Value<'js>> {
    let string: Function = ctx.globals().get("String")?;
    string.call((v,))
}

fn stringify<'js>(ctx: &Ctx<'js>, v: Value<'js>) -> Result<std::string::String> {
    match ctx.json_stringify(v)? {
        Some(s) => s.to_string(),
        None => Ok("null".into()),
    }
}

/// `String(v)` as a Rust string, whatever v is.
fn text<'js>(ctx: &Ctx<'js>, v: Value<'js>) -> std::string::String {
    let json = to_string(ctx, v).and_then(|s| stringify(ctx, s));
    match json {
        // A lone surrogate is written as an escape that serde refuses, so it is replaced.
        Ok(j) => serde_json::from_str(&j).unwrap_or(j),
        Err(_) => {
            ctx.catch();
            "an error that cannot be shown".into()
        }
    }
}

/// Reads what was thrown, or the reason a promise was rejected with.
fn fault<'js>(ctx: &Ctx<'js>, v: Value<'js>) -> Fault {
    let mut f = Fault {
        msg: text(ctx, v.clone()),
        ..Fault::default()
    };
    let Some(o) = v.as_object() else {
        return f;
    };
    let get = |name: &str| -> Option<Value<'js>> {
        match o.get::<_, Value>(name) {
            Ok(v) if !v.is_undefined() && !v.is_null() => Some(v),
            Ok(_) => None,
            Err(_) => {
                ctx.catch();
                None
            }
        }
    };
    if let Some(s) = get("stack") {
        f.stack = format!("{}\n{}", f.msg, text(ctx, s));
    }
    if let Some(m) = get("message") {
        f.msg = text(ctx, m);
    }
    f.plain = get("plain").is_some_and(|p| p.get::<Coerced<bool>>().is_ok_and(|b| b.0));
    f.code = get("code")
        .filter(Value::is_string)
        .map(|c| text(ctx, c))
        .unwrap_or_default();
    f
}

fn js_error<'js>(ctx: &Ctx<'js>, f: &Fault) -> Result<Value<'js>> {
    let e = Exception::from_message(ctx.clone(), &f.msg)?;
    if !f.code.is_empty() {
        e.as_object().set("code", f.code.as_str())?;
    }
    if f.plain {
        e.as_object().set("plain", true)?;
    }
    Ok(e.into_value())
}

/// A promise's resolve and reject functions, kept until the host settles it.
type Settlers = (Persistent<Function<'static>>, Persistent<Function<'static>>);

struct Inner {
    host: HostFn,
    data: usize,
    handlers: RefCell<Option<Persistent<Object<'static>>>>,
    /// The resolve and reject functions of the promises the host has not settled yet.
    promises: RefCell<HashMap<u32, Settlers>>,
}

impl Inner {
    /// Runs one host function and turns its outcome into a return value or a throw.
    fn invoke<'js>(
        &self,
        ctx: &Ctx<'js>,
        function: i32,
        args: &[Value<'js>],
    ) -> Result<Value<'js>> {
        let mut call = Call {
            ctx: ctx.as_raw(),
            args: args.as_ptr() as *const (),
            count: args.len(),
            outcome: Outcome::Undefined,
            thrown: None,
        };
        // SAFETY: the host reads and answers the call before it returns.
        unsafe { (self.host)(self.data, function, &mut call) };
        let thrown = call.thrown.take().map(|t| t.restore(ctx)).transpose()?;
        match call.outcome {
            Outcome::Undefined => Ok(Value::new_undefined(ctx.clone())),
            Outcome::Value(v) => ctx.json_parse(v.to_string()),
            Outcome::Promise(id) => {
                let (promise, resolve, reject) = ctx.promise()?;
                let pair = (
                    Persistent::save(ctx, resolve),
                    Persistent::save(ctx, reject),
                );
                self.promises.borrow_mut().insert(id, pair);
                Ok(promise.into_value())
            }
            Outcome::Rejected(f) => {
                let (promise, _, reject) = ctx.promise()?;
                reject.call::<_, ()>((js_error(ctx, &f)?,))?;
                Ok(promise.into_value())
            }
            Outcome::Throw(f) => Err(ctx.throw(js_error(ctx, &f)?)),
            Outcome::TypeError(f) => Err(Exception::throw_type(ctx, &f.msg)),
            Outcome::Rethrow => Err(ctx.throw(match thrown {
                Some(v) => v,
                None => Value::new_undefined(ctx.clone()),
            })),
        }
    }

    fn register<'js>(&self, ctx: &Ctx<'js>, args: &[Value<'js>]) -> Result<Value<'js>> {
        if self.handlers.borrow().is_some() {
            return Err(Exception::throw_type(
                ctx,
                "glossa.register can only be called once",
            ));
        }
        let given = args
            .first()
            .filter(|v| !v.is_undefined() && !v.is_null())
            .ok_or_else(|| Exception::throw_type(ctx, "glossa.register needs an object"))?;
        let object: Object = ctx
            .globals()
            .get::<_, Function>("Object")?
            .call((given.clone(),))?;
        let mut names = Vec::new();
        for key in object.keys::<std::string::String>() {
            let key = key?;
            if object.get::<_, Value>(key.as_str())?.is_function() {
                names.push(key);
            }
        }
        *self.handlers.borrow_mut() = Some(Persistent::save(ctx, object));
        let list = ctx.json_parse(json!(names).to_string())?;
        self.invoke(ctx, REGISTER, &[list])
    }
}

fn constrain<F>(f: F) -> F
where
    F: for<'js> Fn(Ctx<'js>, Rest<Value<'js>>) -> Result<Value<'js>>,
{
    f
}

fn host_function<'js>(ctx: &Ctx<'js>, inner: &Rc<Inner>, index: i32) -> Result<Function<'js>> {
    let inner = inner.clone();
    Function::new(
        ctx.clone(),
        constrain(move |ctx, args| inner.invoke(&ctx, index, &args.0)),
    )
}

const FREEZE: &str = "(function freeze(o) { for (const v of Object.values(o)) if (typeof v === 'object' && v) freeze(v); Object.freeze(o); })";

fn install(ctx: &Ctx<'_>, inner: &Rc<Inner>, spec: &Spec) -> Result<()> {
    let glossa = Object::new(ctx.clone())?;
    let console = Object::new(ctx.clone())?;
    for (name, value) in &spec.consts {
        glossa.set(name.as_str(), ctx.json_parse(value.to_string())?)?;
    }
    let keep = inner.clone();
    let register = Function::new(
        ctx.clone(),
        constrain(move |ctx, args| keep.register(&ctx, &args.0)),
    )?;
    glossa.set("register", register)?;
    for (i, path) in spec.funcs.iter().enumerate() {
        let f = host_function(ctx, inner, i as i32)?;
        match path.split_once('.') {
            None => glossa.set(path.as_str(), f)?,
            Some(("console", name)) => console.set(name, f)?,
            Some((part, name)) => {
                if !glossa.contains_key(part)? {
                    glossa.set(part, Object::new(ctx.clone())?)?;
                }
                glossa.get::<_, Object>(part)?.set(name, f)?;
            }
        }
    }
    let freeze: Function = ctx.eval(FREEZE)?;
    freeze.call::<_, ()>((glossa.clone(),))?;
    freeze.call::<_, ()>((console.clone(),))?;
    ctx.globals().set("glossa", glossa)?;
    ctx.globals().set("console", console)
}

/// How running something ended.
#[derive(Default, serde::Serialize)]
pub struct Ran {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    #[serde(rename = "noHandler", skip_serializing_if = "std::ops::Not::not")]
    pub no_handler: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
}

/// One plugin's runtime. The fields drop in this order: the context before its runtime.
pub struct Js {
    inner: Rc<Inner>,
    context: Context,
    runtime: Runtime,
    stop: Arc<AtomicBool>,
    /// When the run in progress has had its time, in milliseconds after `born`.
    deadline: Arc<AtomicU64>,
    born: Instant,
    step_ms: u64,
}

impl Drop for Js {
    fn drop(&mut self) {
        // Values kept outside the runtime must be let go of before it is freed.
        self.context.with(|_| {
            self.inner.handlers.borrow_mut().take();
            self.inner.promises.borrow_mut().clear();
        });
        self.runtime.set_interrupt_handler(None);
    }
}

impl Js {
    pub fn new(host: HostFn, data: usize, spec: &str) -> std::result::Result<Js, String> {
        let spec: Spec = serde_json::from_str(spec).map_err(|e| e.to_string())?;
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_max_stack_size(MAX_STACK);
        runtime.set_memory_limit(MAX_MEMORY);
        let stop = Arc::new(AtomicBool::new(false));
        let deadline = Arc::new(AtomicU64::new(u64::MAX));
        let born = Instant::now();
        let (flag, limit) = (stop.clone(), deadline.clone());
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let late = limit.load(Ordering::Relaxed);
            if late != u64::MAX && born.elapsed().as_millis() as u64 > late {
                flag.store(true, Ordering::Relaxed);
            }
            flag.load(Ordering::Relaxed)
        })));
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        let inner = Rc::new(Inner {
            host,
            data,
            handlers: RefCell::new(None),
            promises: RefCell::new(HashMap::new()),
        });
        let js = Js {
            inner,
            context,
            runtime,
            stop,
            deadline,
            born,
            step_ms: spec.step_ms,
        };
        js.context
            .with(|ctx| install(&ctx, &js.inner, &spec).map_err(|e| e.to_string()))?;
        Ok(js)
    }

    /// The flag that stops running JavaScript. It may be set from any thread.
    pub fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }

    /// Runs `f`, then the promise jobs it left behind.
    fn run(&self, f: impl for<'js> FnOnce(&Ctx<'js>, &mut Ran) -> Result<()>) -> Ran {
        let mut ran = Ran::default();
        if self.step_ms > 0 {
            let now = self.born.elapsed().as_millis() as u64;
            self.deadline.store(now + self.step_ms, Ordering::Relaxed);
        }
        self.context.with(|ctx| {
            // QuickJS measures its stack from where it last was, and Go may call from any of its
            // threads. Without this, a move to another thread reads as a stack overflow.
            // SAFETY: the context is live, and this is the thread that runs it now.
            unsafe {
                rquickjs::qjs::JS_UpdateStackTop(rquickjs::qjs::JS_GetRuntime(
                    ctx.as_raw().as_ptr(),
                ))
            };
            if let Err(e) = f(&ctx, &mut ran) {
                ran.fault = Some(match e {
                    Error::Exception => fault(&ctx, ctx.catch()),
                    other => Fault {
                        msg: other.to_string(),
                        ..Fault::default()
                    },
                });
            }
            // A job that throws rejects its promise; the queue goes on.
            while !self.stop.load(Ordering::Relaxed) {
                match ctx.drain_jobs() {
                    Ok(()) => break,
                    Err(thrown) => drop(thrown.into_value(&ctx)),
                }
            }
        });
        // An interrupted async function only rejects its promise, so the flag is what tells.
        ran.interrupted = self.stop.load(Ordering::Relaxed);
        ran
    }

    /// Loads the plugin's code, as a sloppy-mode script.
    pub fn load(&self, filename: &str, code: &str) -> Ran {
        self.run(|ctx, _| {
            let mut options = EvalOptions::default();
            options.strict = false;
            options.filename = Some(filename.into());
            ctx.eval_with_options::<(), _>(code, options)
        })
    }

    /// Calls a handler with the arguments in `args` (a JSON array). Its end is reported to the
    /// host function `DONE` under `number`, during this or a later run.
    pub fn call(&self, name: &str, args: &str, number: u32) -> Ran {
        let inner = self.inner.clone();
        self.run(move |ctx, ran| {
            let saved = inner.handlers.borrow().clone();
            let handlers = saved.map(|h| h.restore(ctx)).transpose()?;
            let handler = match &handlers {
                Some(h) => h.get::<_, Value>(name)?.into_function(),
                None => None,
            };
            let (Some(handlers), Some(handler)) = (handlers, handler) else {
                ran.no_handler = true;
                return Ok(());
            };
            let list: Vec<Value> = ctx.json_parse(args)?.get()?;
            let mut call_args = rquickjs::function::Args::new(ctx.clone(), list.len());
            call_args.this(handlers)?;
            call_args.push_args(list)?;
            let result: Value = handler.call_arg(call_args)?;
            // Promise.resolve(result).then(ok, fail)
            let (promise, resolve, _) = ctx.promise()?;
            resolve.call::<_, ()>((result,))?;
            then(ctx, &inner, &promise, number)
        })
    }

    /// Settles a promise a host function made: `payload` is the value's JSON, or when `ok` is
    /// false a `Fault`'s. A number that is not waiting is ignored.
    pub fn settle(&self, id: u32, ok: bool, payload: &str) -> Ran {
        let inner = self.inner.clone();
        self.run(move |ctx, _| {
            let Some((resolve, reject)) = inner.promises.borrow_mut().remove(&id) else {
                return Ok(());
            };
            let (resolve, reject) = (resolve.restore(ctx)?, reject.restore(ctx)?);
            if ok {
                resolve.call((ctx.json_parse(payload)?,))
            } else {
                let f: Fault = serde_json::from_str(payload).unwrap_or_default();
                reject.call((js_error(ctx, &f)?,))
            }
        })
    }

    /// Adds a global function, answered by the host like the glossa functions. For tests.
    pub fn global(&self, name: &str, index: i32) -> Ran {
        self.run(|ctx, _| {
            ctx.globals()
                .set(name, host_function(ctx, &self.inner, index)?)
        })
    }
}

fn then<'js>(ctx: &Ctx<'js>, inner: &Rc<Inner>, promise: &Promise<'js>, number: u32) -> Result<()> {
    let done = |ok: bool| {
        let inner = inner.clone();
        Function::new(
            ctx.clone(),
            constrain(move |ctx, args| {
                let given = args
                    .0
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| Value::new_undefined(ctx.clone()));
                // The outcome crosses as JSON text: the result's, or a Fault's.
                let (ok, outcome) = match ok.then(|| stringify(&ctx, given.clone())) {
                    Some(Ok(j)) => (true, j),
                    Some(Err(_)) => (false, json!(fault(&ctx, ctx.catch())).to_string()),
                    None => (false, json!(fault(&ctx, given)).to_string()),
                };
                let args = json!([number, ok, outcome]);
                let list: Vec<Value> = ctx.json_parse(args.to_string())?.get()?;
                inner.invoke(&ctx, DONE, &list)
            }),
        )
    };
    let attach: Function = promise.get("then")?;
    let mut args = rquickjs::function::Args::new(ctx.clone(), 2);
    args.this(promise.clone())?;
    args.push_arg(done(true)?)?;
    args.push_arg(done(false)?)?;
    attach.call_arg(args)
}
