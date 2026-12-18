//! The only execution boundary between the host and the Scheme VM.
use super::{
    adapter::{from_steel, to_steel},
    write, Value,
};
use std::{cell::RefCell, sync::Arc};
use steel::{
    rerrs::ErrorKind,
    steel_vm::{engine::Engine, register_fn::RegisterFn},
    SteelErr, SteelVal,
};

pub type EvalResult = Result<Value, String>;
pub trait HostDispatch {
    fn apply(&self, name: &str, args: &[Value]) -> Option<EvalResult>;
}

pub struct Runtime(
    RefCell<Engine>,
    std::sync::mpsc::SyncSender<Option<std::time::Instant>>,
);

/// One watchdog per live VM. The rendezvous channel orders cancellation before
/// the next call. Interrupts are cooperative at the interpreter's safepoints.
fn watchdog(
    engine: &Engine,
) -> Result<std::sync::mpsc::SyncSender<Option<std::time::Instant>>, String> {
    use std::{
        sync::mpsc::{sync_channel, RecvTimeoutError},
        time::Instant,
    };
    let (tx, rx) = sync_channel::<Option<Instant>>(0);
    let controller = engine.get_thread_state_controller();
    std::thread::Builder::new()
        .name("scheme-watchdog".into())
        .spawn(move || {
            while let Ok(Some(deadline)) = rx.recv() {
                if matches!(
                    rx.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                    Err(RecvTimeoutError::Timeout)
                ) {
                    controller.interrupt();
                    if rx.recv().is_err() {
                        break;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

impl Runtime {
    pub fn new(
        host: Arc<dyn HostDispatch + Send + Sync>,
        bindings: &[(&'static str, usize)],
    ) -> Result<Self, String> {
        // Start with a bare VM. Only portable procedures cross into a plugin.
        let mut engine = Engine::new_raw_no_kernel();
        let library = steel::steel_vm::primitives::sandboxed_prelude();
        for name in include_str!("procedures.txt").split_whitespace() {
            let value = library
                .try_get_ref(name)
                .ok_or_else(|| format!("Scheme backend missing procedure {name}"))?;
            engine.register_value(name, value);
        }
        engine
            .run(include_str!("base.scm"))
            .map_err(|e| e.to_string())?;
        for &(name, arity) in bindings {
            let host = host.clone();
            let invoke = move |args: &[SteelVal]| {
                let result = || {
                    let values = args.iter().map(from_steel).collect::<Result<Vec<_>, _>>()?;
                    let value = host
                        .apply(name, &values)
                        .ok_or_else(|| format!("unknown binding {name}"))??;
                    to_steel(&value)
                };
                result().map_err(|e| SteelErr::new(ErrorKind::Generic, e))
            };
            match arity {
                0 => {
                    engine.register_fn(name, move || invoke(&[]));
                }
                1 => {
                    engine.register_fn(name, move |a: SteelVal| invoke(&[a]));
                }
                2 => {
                    engine.register_fn(name, move |a: SteelVal, b: SteelVal| invoke(&[a, b]));
                }
                3 => {
                    engine.register_fn(name, move |a: SteelVal, b: SteelVal, c: SteelVal| {
                        invoke(&[a, b, c])
                    });
                }
                _ => return Err(format!("unsupported host arity {arity}")),
            }
        }
        let timer = watchdog(&engine)?;
        Ok(Self(RefCell::new(engine), timer))
    }

    pub fn define(&self, id: usize, params: &[String], body: &[Value]) -> Result<(), String> {
        let forms = body.iter().map(write).collect::<Vec<_>>().join("\n");
        let code = format!("(define (kaos-hook-{id} {}) {forms})", params.join(" "));
        self.0
            .borrow_mut()
            .run(code)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn call(&self, id: usize, args: &[Value]) -> EvalResult {
        let values = args.iter().map(to_steel).collect::<Result<Vec<_>, _>>()?;
        let mut engine = self.0.borrow_mut();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        self.1
            .send(Some(deadline))
            .map_err(|_| "Scheme timer unavailable")?;
        let result = engine.call_function_by_name_with_args(&format!("kaos-hook-{id}"), values);
        self.1.send(None).map_err(|_| "Scheme timer unavailable")?;
        engine.get_thread_state_controller().resume();
        if std::time::Instant::now() >= deadline {
            return Err("hook exceeded 2 second deadline".into());
        }
        from_steel(&result.map_err(|e| e.to_string())?)
    }
}
