use std::sync::Arc;
use std::sync::RwLock;
use tokio::sync::mpsc;

use restingstate_core::Interpreter;
use restingstate_core::StateValue;
use restingstate_core::actions::ActionRegistry;
use restingstate_core::actor_logic::ActorLogic;
use restingstate_core::clock::Clock;
use restingstate_core::guards::GuardRegistry;
use xstate_ir::{StateNode, StateType};

use crate::handle::{ActorHandle, ActorStatus};

fn is_final_state(state: &StateValue, states: &[StateNode]) -> bool {
    match state {
        StateValue::Atomic(name) => states
            .iter()
            .any(|s| s.name == *name && s.node_type == StateType::Final),
        StateValue::Compound {
            state: compound_name,
            child,
        } => {
            let compound = states.iter().find(|s| s.name == *compound_name);
            match compound {
                Some(c) => is_final_state(child, &c.children),
                None => false,
            }
        }
        StateValue::Parallel { regions } => regions.iter().all(|(region_name, region_value)| {
            let region = states.iter().find(|s| s.name == *region_name);
            match region {
                Some(r) => is_final_state(region_value, &r.children),
                None => false,
            }
        }),
    }
}

fn find_state_node<'a>(name: &str, states: &'a [StateNode]) -> Option<&'a StateNode> {
    for state in states {
        if state.name == name {
            return Some(state);
        }
        if let Some(found) = find_state_node(name, &state.children) {
            return Some(found);
        }
    }
    None
}

enum ActorCommand {
    Event(serde_json::Value),
    Stop,
}

pub(crate) struct ActorMessage {
    pub target: String,
    pub event: serde_json::Value,
}

pub(crate) struct SpawnRequest {
    pub parent_id: String,
    pub machine_id: String,
    pub actor_id: String,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_actor(
    interpreter: Interpreter,
    clock: impl Clock + 'static,
    parent_id: String,
    actor_id: String,
    initial_state: Option<StateValue>,
    initial_context: Option<serde_json::Value>,
    on_stop: impl Fn() + Send + 'static,
    outgoing: mpsc::UnboundedSender<ActorMessage>,
    spawn_tx: mpsc::UnboundedSender<SpawnRequest>,
    guards: GuardRegistry,
    actions: ActionRegistry,
) -> Box<dyn ActorHandle> {
    let state = initial_state.unwrap_or_else(|| interpreter.initial_state());
    let context = initial_context.unwrap_or_else(|| interpreter.initial_context());

    let state = Arc::new(RwLock::new(state));
    let context = Arc::new(RwLock::new(context));
    let status = Arc::new(RwLock::new(ActorStatus::Running));

    let (tx, mut rx) = mpsc::unbounded_channel::<ActorCommand>();

    let state_clone = state.clone();
    let context_clone = context.clone();
    let status_clone = status.clone();
    let _done_id = format!("done.invoke.{}", actor_id);
    let _error_id = format!("error.platform.{}", actor_id);

    tokio::spawn(async move {
        let mut current_state = state_clone.read().unwrap().clone();
        let mut current_context = context_clone.read().unwrap().clone();

        loop {
            let cmd = rx.recv().await;
            match cmd {
                Some(ActorCommand::Stop) => {
                    on_stop();
                    *status_clone.write().unwrap() = ActorStatus::Stopped;
                    break;
                }
                Some(ActorCommand::Event(event)) => {
                    let current_status = *status_clone.read().unwrap();
                    if current_status != ActorStatus::Running {
                        continue;
                    }

                    let guards = |name: &str, ctx: &serde_json::Value, evt: &serde_json::Value| {
                        guards.evaluate(name, ctx, evt)
                    };

                    let outgoing_actions = outgoing.clone();
                    let parent_actions = parent_id.clone();
                    let spawn_tx_for_actions = spawn_tx.clone();
                    let actor_id_for_actions = actor_id.clone();
                    let registry_actions = &actions;
                    // SAFETY: `raw` points to `current_context`, which `send`
                    // also borrows mutably. The closures are called
                    // sequentially by `send` (never re-entrantly), so there is
                    // no data race.
                    let raw_context = &mut current_context as *mut serde_json::Value;
                    let mut actions =
                        move |name: &str,
                              args: &[serde_json::Value],
                              event_payload: &serde_json::Value| {
                            match name {
                                "xstate.send_to" => {
                                    let target =
                                        args.first().and_then(|v| v.as_str()).unwrap_or("");
                                    let event =
                                        args.get(1).cloned().unwrap_or(serde_json::Value::Null);
                                    let _ = outgoing_actions.send(ActorMessage {
                                        target: target.to_string(),
                                        event,
                                    });
                                }
                                "xstate.send_parent" => {
                                    let event =
                                        args.first().cloned().unwrap_or(serde_json::Value::Null);
                                    let _ = outgoing_actions.send(ActorMessage {
                                        target: parent_actions.clone(),
                                        event,
                                    });
                                }
                                "xstate.spawn" => {
                                    let machine_id = args
                                        .first()
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let child_actor_id = args
                                        .get(1)
                                        .and_then(|v| v.as_str())
                                        .map(|s| s.to_string())
                                        .unwrap_or_else(|| {
                                            format!("{}.child", actor_id_for_actions)
                                        });
                                    let _ = spawn_tx_for_actions.send(SpawnRequest {
                                        parent_id: actor_id_for_actions.clone(),
                                        machine_id,
                                        actor_id: child_actor_id,
                                    });
                                }
                                _ => registry_actions.dispatch(name, args, event_payload, unsafe {
                                    &mut *raw_context
                                }),
                            }
                        };

                    let new_state = interpreter.send(
                        &current_state,
                        &event,
                        &mut current_context,
                        &guards,
                        &mut actions,
                        &clock,
                    );

                    if let Some(ref new_state) = new_state
                        && is_final_state(new_state, &interpreter.machine().states)
                    {
                        *status_clone.write().unwrap() = ActorStatus::Done;
                        let context = current_context.clone();
                        let done_event = serde_json::json!({
                            "type": format!("done.invoke.{}", actor_id),
                            "output": context,
                        });
                        let _ = outgoing.send(ActorMessage {
                            target: parent_id.clone(),
                            event: done_event,
                        });
                        break;
                    }

                    if let Some(ref s) = new_state {
                        current_state = s.clone();
                        *state_clone.write().unwrap() = current_state.clone();
                        *context_clone.write().unwrap() = current_context.clone();
                    }

                    // After the transition, check for invoke config
                    if let Some(ref new_state_val) = new_state {
                        let state_name = match new_state_val {
                            StateValue::Atomic(name) => name.clone(),
                            StateValue::Compound { state, .. } => state.clone(),
                            StateValue::Parallel { regions } => {
                                regions.first().map(|(n, _)| n.clone()).unwrap_or_default()
                            }
                        };

                        if let Some(state_node) =
                            find_state_node(&state_name, &interpreter.machine().states)
                            && let Some(ref invoke_config) = state_node.invoke
                        {
                            let invoke_id = invoke_config
                                .id
                                .clone()
                                .unwrap_or_else(|| format!("{}.{}", actor_id, invoke_config.src));
                            let _ = spawn_tx.send(SpawnRequest {
                                parent_id: actor_id.clone(),
                                machine_id: invoke_config.src.clone(),
                                actor_id: invoke_id,
                            });
                        }
                    }
                }
                None => break,
            }
        }
    });

    Box::new(ActorHandleImpl {
        state,
        context,
        sender: tx,
        status,
    })
}

struct ActorHandleImpl {
    state: Arc<RwLock<StateValue>>,
    context: Arc<RwLock<serde_json::Value>>,
    sender: mpsc::UnboundedSender<ActorCommand>,
    status: Arc<RwLock<ActorStatus>>,
}

impl ActorHandle for ActorHandleImpl {
    fn send(&self, event: serde_json::Value) {
        let _ = self.sender.send(ActorCommand::Event(event));
    }

    fn stop(&self) {
        let _ = self.sender.send(ActorCommand::Stop);
    }

    fn snapshot(&self) -> serde_json::Value {
        let state = self.state.read().unwrap();
        let context = self.context.read().unwrap();
        serde_json::json!({
            "value": serde_json::to_value(&*state).unwrap_or_default(),
            "context": &*context,
        })
    }

    fn status(&self) -> ActorStatus {
        *self.status.read().unwrap()
    }
}

struct LogicHandleImpl {
    snapshot: Arc<RwLock<serde_json::Value>>,
    sender: mpsc::UnboundedSender<ActorCommand>,
    status: Arc<RwLock<ActorStatus>>,
}

impl ActorHandle for LogicHandleImpl {
    fn send(&self, event: serde_json::Value) {
        let _ = self.sender.send(ActorCommand::Event(event));
    }

    fn stop(&self) {
        let _ = self.sender.send(ActorCommand::Stop);
    }

    fn snapshot(&self) -> serde_json::Value {
        self.snapshot.read().unwrap().clone()
    }

    fn status(&self) -> ActorStatus {
        *self.status.read().unwrap()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_actor_logic(
    mut logic: Box<dyn ActorLogic>,
    _parent_id: String,
    _actor_id: String,
    on_stop: impl Fn() + Send + 'static,
    _outgoing: mpsc::UnboundedSender<ActorMessage>,
    _spawn_tx: mpsc::UnboundedSender<SpawnRequest>,
) -> Box<dyn ActorHandle> {
    let initial_snapshot = logic.initial_snapshot();
    let snapshot = Arc::new(RwLock::new(initial_snapshot));
    let status = Arc::new(RwLock::new(ActorStatus::Running));

    let (tx, mut rx) = mpsc::unbounded_channel::<ActorCommand>();

    let snapshot_clone = snapshot.clone();
    let status_clone = status.clone();

    tokio::spawn(async move {
        let mut current_snapshot = snapshot_clone.read().unwrap().clone();

        loop {
            let cmd = rx.recv().await;
            match cmd {
                Some(ActorCommand::Stop) => {
                    logic.stop();
                    on_stop();
                    *status_clone.write().unwrap() = ActorStatus::Stopped;
                    break;
                }
                Some(ActorCommand::Event(event)) => {
                    let current_status = *status_clone.read().unwrap();
                    if current_status != ActorStatus::Running {
                        continue;
                    }

                    let _output_events = logic.receive(event, &mut current_snapshot);

                    *snapshot_clone.write().unwrap() = current_snapshot.clone();
                }
                None => break,
            }
        }
    });

    Box::new(LogicHandleImpl {
        snapshot,
        sender: tx,
        status,
    })
}
