use napi_derive::napi;
use restingstate_core::clock::InstantClock;
use restingstate_core::{Interpreter, StateValue};
use std::cell::RefCell;
use xstate_ir::Machine;

#[napi]
pub struct JsMachine {
    interpreter: Interpreter,
    state: RefCell<StateValue>,
    context: RefCell<serde_json::Value>,
}

#[napi]
impl JsMachine {
    #[napi(constructor)]
    pub fn new(machine_json: String) -> napi::Result<Self> {
        let machine: Machine = serde_json::from_str(&machine_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid machine JSON: {}", e)))?;
        let interpreter = Interpreter::new(machine.clone());
        let state = interpreter.initial_state();
        let context = interpreter.initial_context();
        Ok(JsMachine {
            interpreter,
            state: RefCell::new(state),
            context: RefCell::new(context),
        })
    }

    #[napi(factory)]
    pub fn from_ir(machine_json: String, context_json: String) -> napi::Result<Self> {
        let machine: Machine = serde_json::from_str(&machine_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid machine JSON: {}", e)))?;
        let context: serde_json::Value = serde_json::from_str(&context_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid context JSON: {}", e)))?;
        let interpreter = Interpreter::new(machine);
        let state = interpreter.initial_state();
        Ok(JsMachine {
            interpreter,
            state: RefCell::new(state),
            context: RefCell::new(context),
        })
    }

    #[napi(factory)]
    pub fn from_persisted(machine_json: String, snapshot_json: String) -> napi::Result<Self> {
        let machine: Machine = serde_json::from_str(&machine_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid machine JSON: {}", e)))?;
        let snapshot: serde_json::Value = serde_json::from_str(&snapshot_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid snapshot JSON: {}", e)))?;
        let interpreter = Interpreter::new(machine);
        let (state, context) = interpreter
            .restore_persisted(&snapshot)
            .map_err(|e| napi::Error::from_reason(format!("Restore failed: {}", e)))?;
        Ok(JsMachine {
            interpreter,
            state: RefCell::new(state),
            context: RefCell::new(context),
        })
    }

    #[napi]
    pub fn persisted_snapshot(&self) -> napi::Result<String> {
        let state = self.state.borrow();
        let context = self.context.borrow();
        let snap = self.interpreter.persisted_snapshot(&state, &context);
        serde_json::to_string(&snap)
            .map_err(|e| napi::Error::from_reason(format!("Serialize error: {}", e)))
    }

    #[napi]
    pub fn snapshot(&self) -> napi::Result<String> {
        let state_value = serde_json::to_value(&*self.state.borrow())
            .map_err(|e| napi::Error::from_reason(format!("Serialize error: {}", e)))?;
        let snapshot = serde_json::json!({
            "value": state_value,
            "context": self.context.borrow().clone(),
        });
        serde_json::to_string(&snapshot)
            .map_err(|e| napi::Error::from_reason(format!("Serialize error: {}", e)))
    }

    #[napi]
    pub fn send(&self, event_json: String) -> napi::Result<Option<String>> {
        let event: serde_json::Value = serde_json::from_str(&event_json)
            .map_err(|e| napi::Error::from_reason(format!("Invalid event JSON: {}", e)))?;

        let mut context = self.context.borrow_mut();
        let current_state = self.state.borrow().clone();

        let guards =
            |name: &str, ctx: &serde_json::Value, _event_payload: &serde_json::Value| -> bool {
                if let Some(val) = ctx.get(name) {
                    matches!(val, serde_json::Value::Bool(true))
                } else {
                    true
                }
            };

        let mut actions =
            |_name: &str, _args: &[serde_json::Value], _event_payload: &serde_json::Value| {};

        let clock = InstantClock::new();

        match self.interpreter.send(
            &current_state,
            &event,
            &mut context,
            &guards,
            &mut actions,
            &clock,
        ) {
            Some(new_state) => {
                *self.state.borrow_mut() = new_state;
                let state_value = serde_json::to_value(&*self.state.borrow())
                    .map_err(|e| napi::Error::from_reason(format!("Serialize error: {}", e)))?;
                let snapshot = serde_json::json!({
                    "value": state_value,
                    "context": context.clone(),
                });
                let json = serde_json::to_string(&snapshot)
                    .map_err(|e| napi::Error::from_reason(format!("Serialize error: {}", e)))?;
                Ok(Some(json))
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xstate_ir::{ContextSchema, Machine, StateNode, StateType, Transition};

    fn toggle_machine_json() -> String {
        let machine = Machine {
            id: "toggle".into(),
            initial: "inactive".into(),
            context: ContextSchema { fields: vec![] },
            states: vec![
                StateNode {
                    name: "inactive".into(),
                    description: None,
                    initial: None,
                    entry: vec![],
                    exit: vec![],
                    transitions: vec![Transition {
                        event: "TOGGLE".into(),
                        target: Some("active".into()),
                        guard: None,
                        actions: vec![],
                        description: None,
                        delay_ms: None,
                        targets: vec![],
                    }],
                    children: vec![],
                    node_type: StateType::Atomic,
                    tags: vec![],
                    invoke: None,
                    on_done: vec![],
                    output: None,
                },
                StateNode {
                    name: "active".into(),
                    description: None,
                    initial: None,
                    entry: vec![],
                    exit: vec![],
                    transitions: vec![Transition {
                        event: "TOGGLE".into(),
                        target: Some("inactive".into()),
                        guard: None,
                        actions: vec![],
                        description: None,
                        delay_ms: None,
                        targets: vec![],
                    }],
                    children: vec![],
                    node_type: StateType::Atomic,
                    tags: vec![],
                    invoke: None,
                    on_done: vec![],
                    output: None,
                },
            ],

            setup: None,
        };
        serde_json::to_string(&machine).unwrap()
    }

    #[test]
    fn test_construct_toggle_machine() {
        let json = toggle_machine_json();
        let machine = JsMachine::new(json).unwrap();
        let snapshot = machine.snapshot().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snap["value"], serde_json::json!("inactive"));
    }

    #[test]
    fn test_initial_snapshot() {
        let json = toggle_machine_json();
        let machine = JsMachine::new(json).unwrap();
        let snapshot = machine.snapshot().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snap["context"], serde_json::json!({}));
    }

    #[test]
    fn test_send_transition() {
        let json = toggle_machine_json();
        let machine = JsMachine::new(json).unwrap();
        let event = serde_json::json!({"type": "TOGGLE"}).to_string();
        let result = machine.send(event).unwrap().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(snap["value"], serde_json::json!("active"));
    }

    #[test]
    fn test_send_unknown_event() {
        let json = toggle_machine_json();
        let machine = JsMachine::new(json).unwrap();
        let event = serde_json::json!({"type": "UNKNOWN"}).to_string();
        let result = machine.send(event).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_persisted_round_trip() {
        let json = toggle_machine_json();
        let machine = JsMachine::new(json.clone()).unwrap();
        machine
            .send(serde_json::json!({"type": "TOGGLE"}).to_string())
            .unwrap()
            .unwrap();

        let persisted = machine.persisted_snapshot().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&persisted).unwrap();
        assert_eq!(snap["value"], serde_json::json!("active"));
        assert_eq!(snap["version"], 1);
        assert!(snap["history"].is_object());
        assert!(snap["entry_times"].is_object());

        let restored = JsMachine::from_persisted(json, persisted).unwrap();
        let snapshot = restored.snapshot().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snap["value"], serde_json::json!("active"));
    }

    #[test]
    fn test_from_persisted_accepts_old_format() {
        let json = toggle_machine_json();
        let machine =
            JsMachine::from_persisted(json, r#"{"value":"active","context":{}}"#.into()).unwrap();
        let snapshot = machine.snapshot().unwrap();
        let snap: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snap["value"], serde_json::json!("active"));
    }
}
