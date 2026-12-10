//! OBS actions triggered by native oraja scene events.
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    websocket_host: String,
    websocket_port: u16,
    obs_control_settings: Vec<Action>,
    monitor_source_name: String,
    recognition_settings: BTreeMap<String, crate::oraja_recognition::Condition>,
}

fn recognize(dir: &Path) -> Result<Option<&'static str>> {
    let settings: Settings =
        serde_json::from_slice(&std::fs::read(dir.join("oraja-stream.json"))?)?;
    if settings.monitor_source_name.is_empty() || settings.recognition_settings.is_empty() {
        return Ok(None);
    }
    let host = if settings.websocket_host.is_empty() {
        "127.0.0.1"
    } else {
        &settings.websocket_host
    };
    let port = if settings.websocket_port == 0 {
        4455
    } else {
        settings.websocket_port
    };
    let mut ws = crate::sdvx_stream::obs_connect(&format!("{host}:{port}"))?;
    let data = crate::sdvx_stream::obs_request(
        &mut ws,
        "GetSourceScreenshot",
        json!({"sourceName":settings.monitor_source_name,"imageFormat":"png"}),
    )?;
    let encoded = data["imageData"].as_str().context("OBS screenshot")?;
    let encoded = encoded.split_once(',').map_or(encoded, |(_, data)| data);
    let image = image::load_from_memory(&STANDARD.decode(encoded)?)?;
    Ok(crate::oraja_recognition::scene(
        &image,
        &settings.recognition_settings,
    ))
}

#[derive(Default, Debug, PartialEq, Eq)]
struct State {
    dir: Option<PathBuf>,
    scene: Option<String>,
}

// Advance only after the action succeeds, so a failed step is retried without
// losing the old scene or reporting that an unexecuted transition occurred.
fn transition<F>(
    state: &mut State,
    desired: Option<(&Path, Option<&str>)>,
    mut run: F,
) -> Result<()>
where
    F: FnMut(&Path, &str) -> Result<()>,
{
    loop {
        let desired_dir = desired.map(|(dir, _)| dir);
        let desired_scene = desired.and_then(|(_, scene)| scene);
        if state.dir.as_deref() != desired_dir {
            if let Some(dir) = state.dir.as_deref() {
                if let Some(scene) = state.scene.as_deref() {
                    run(dir, &format!("{scene}_end"))?;
                    state.scene = None;
                } else {
                    run(dir, "app_end")?;
                    state.dir = None;
                }
            } else if let Some(dir) = desired_dir {
                run(dir, "app_start")?;
                state.dir = Some(dir.to_owned());
            } else {
                return Ok(());
            }
        } else if state.scene.as_deref() != desired_scene {
            let dir = state
                .dir
                .as_deref()
                .expect("scene requires active directory");
            if let Some(scene) = state.scene.as_deref() {
                run(dir, &format!("{scene}_end"))?;
                state.scene = None;
            } else if let Some(scene) = desired_scene {
                run(dir, &format!("{scene}_start"))?;
                state.scene = Some(scene.to_owned());
            } else {
                return Ok(());
            }
        } else {
            return Ok(());
        }
    }
}

#[derive(Deserialize)]
struct Action {
    trigger: String,
    action: String,
    #[serde(default)]
    scene_name: String,
    #[serde(default)]
    source_name: String,
    #[serde(default)]
    target_scene: String,
}

fn execute(dir: &Path, trigger: &str) -> Result<()> {
    if !dir.join("oraja-stream.json").is_file() {
        return Ok(());
    }
    let settings: Settings =
        serde_json::from_slice(&std::fs::read(dir.join("oraja-stream.json"))?)?;
    let actions: Vec<_> = settings
        .obs_control_settings
        .iter()
        .filter(|a| a.trigger == trigger)
        .collect();
    if actions.is_empty() {
        return Ok(());
    }
    let host = if settings.websocket_host.is_empty() {
        "127.0.0.1"
    } else {
        &settings.websocket_host
    };
    let port = if settings.websocket_port == 0 {
        4455
    } else {
        settings.websocket_port
    };
    let mut ws = crate::sdvx_stream::obs_connect(&format!("{host}:{port}"))?;
    for action in actions {
        match action.action.as_str() {
            "switch_scene" => {
                crate::sdvx_stream::obs_request(
                    &mut ws,
                    "SetCurrentProgramScene",
                    json!({"sceneName":action.target_scene}),
                )?;
            }
            "show_source" | "hide_source" => {
                let item = crate::sdvx_stream::obs_request(
                    &mut ws,
                    "GetSceneItemId",
                    json!({"sceneName":action.scene_name,"sourceName":action.source_name}),
                )?;
                let id = item.get("sceneItemId").context("OBS scene item ID")?;
                crate::sdvx_stream::obs_request(
                    &mut ws,
                    "SetSceneItemEnabled",
                    json!({"sceneName":action.scene_name,"sceneItemId":id,"sceneItemEnabled":action.action == "show_source"}),
                )?;
            }
            _ => {}
        }
    }
    let _ = ws.close(None);
    Ok(())
}

enum Message {
    Update(PathBuf, String),
    Shutdown,
}

#[derive(Default)]
pub struct OrajaObs {
    sender: Option<mpsc::Sender<Message>>,
    thread: Option<JoinHandle<()>>,
    input: Option<(PathBuf, String)>,
    error: Arc<Mutex<Option<String>>>,
}

fn set_error(error: &Mutex<Option<String>>, value: Option<String>) {
    if let Ok(mut current) = error.lock() {
        *current = value;
    }
}

impl OrajaObs {
    pub fn update(&mut self, dir: &Path, scene: &str) {
        if self
            .input
            .as_ref()
            .is_some_and(|(d, s)| d == dir && s == scene)
        {
            return;
        }
        if self.sender.is_none() {
            let (sender, receiver) = mpsc::channel();
            let error = self.error.clone();
            self.thread = Some(thread::spawn(move || {
                let mut state = State::default();
                let mut input: Option<(PathBuf, String)> = None;
                let mut config: Option<(PathBuf, Option<Vec<u8>>)> = None;
                loop {
                    match receiver.recv_timeout(Duration::from_secs(1)) {
                        Ok(Message::Update(dir, scene)) => input = Some((dir, scene)),
                        Ok(Message::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if let Some((dir, scene)) = &input {
                        let current = (
                            dir.clone(),
                            std::fs::read(dir.join("oraja-stream.json")).ok(),
                        );
                        if config
                            .as_ref()
                            .is_some_and(|old| old.0 == *dir && *old != current)
                        {
                            // Reapply startup and current-scene actions to changed settings.
                            state = State::default();
                        }
                        config = Some(current);
                        // Start immediately even if recognition has not yet identified a scene.
                        let start = if state.dir.as_deref() != Some(dir.as_path()) {
                            transition(&mut state, Some((dir, None)), execute)
                        } else {
                            Ok(())
                        };
                        // Preserve an existing scene until recognition returns a definite result.
                        let result = start.and_then(|()| {
                            let detected = if matches!(scene.as_str(), "select" | "play" | "result")
                            {
                                Ok(Some(scene.as_str()))
                            } else if dir.join("oraja-stream.json").is_file() {
                                recognize(dir)
                            } else {
                                Ok(None)
                            };
                            detected.and_then(|scene| {
                                transition(&mut state, Some((dir, scene)), execute)
                            })
                        });
                        set_error(&error, result.err().map(|e| format!("OBS: {e:#}")));
                    }
                }
                let shutdown = transition(&mut state, None, execute);
                if let Err(e) = shutdown {
                    // Attempt app_end even when a scene-end action failed.
                    if let Some(dir) = &state.dir {
                        let _ = execute(dir, "app_end");
                    }
                    set_error(&error, Some(format!("OBS shutdown: {e:#}")));
                }
            }));
            self.sender = Some(sender);
        }
        if let Some(sender) = &self.sender {
            let _ = sender.send(Message::Update(dir.to_owned(), scene.to_owned()));
        }
        self.input = Some((dir.to_owned(), scene.to_owned()));
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|value| value.clone())
    }

    /// Wait for scene-end and app-end actions on the OBS thread during application shutdown.
    pub fn shutdown(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(Message::Shutdown);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.input = None;
    }
}

impl Drop for OrajaObs {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(Message::Shutdown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[test]
    fn settings_errors_are_visible_and_fixed_settings_retry() {
        let dir = std::env::temp_dir().join(format!("rhythstats-oraja-obs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("oraja-stream.json"), "broken").unwrap();
        let mut obs = OrajaObs::default();
        obs.update(&dir, "");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while obs.error().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(obs.error().is_some());
        std::fs::write(dir.join("oraja-stream.json"), "{}").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while obs.error().is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(obs.error(), None);
        obs.shutdown();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lifecycle_handles_unknown_and_shutdown_in_order() {
        let dir = Path::new("test");
        let mut state = State::default();
        let mut calls = Vec::new();
        let mut run = |_: &Path, name: &str| {
            calls.push(name.to_owned());
            Ok(())
        };
        transition(&mut state, Some((dir, None)), &mut run).unwrap();
        transition(&mut state, Some((dir, Some("play"))), &mut run).unwrap();
        transition(&mut state, Some((dir, None)), &mut run).unwrap();
        transition(&mut state, Some((dir, Some("select"))), &mut run).unwrap();
        transition(&mut state, None, &mut run).unwrap();
        assert_eq!(
            calls,
            [
                "app_start",
                "play_start",
                "play_end",
                "select_start",
                "select_end",
                "app_end"
            ]
        );
        assert_eq!(state, State::default());
    }

    #[test]
    fn failed_transition_retries_the_unfinished_step() {
        let dir = Path::new("test");
        let mut state = State::default();
        let mut calls = Vec::new();
        transition(&mut state, Some((dir, Some("play"))), |_, trigger| {
            calls.push(trigger.to_owned());
            Ok(())
        })
        .unwrap();
        let error = transition(&mut state, Some((dir, Some("result"))), |_, trigger| {
            calls.push(trigger.to_owned());
            if trigger == "play_end" {
                bail!("offline")
            } else {
                Ok(())
            }
        });
        assert!(error.is_err());
        assert_eq!(state.scene.as_deref(), Some("play"));
        transition(&mut state, Some((dir, Some("result"))), |_, trigger| {
            calls.push(trigger.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(
            calls,
            [
                "app_start",
                "play_start",
                "play_end",
                "play_end",
                "result_start"
            ]
        );
    }

    #[test]
    fn changing_directory_ends_old_lifecycle_first() {
        let mut state = State::default();
        let mut calls = Vec::new();
        let mut run = |dir: &Path, trigger: &str| {
            calls.push(format!("{}:{trigger}", dir.display()));
            Ok(())
        };
        transition(&mut state, Some((Path::new("old"), Some("play"))), &mut run).unwrap();
        transition(&mut state, Some((Path::new("new"), None)), &mut run).unwrap();
        assert_eq!(
            calls,
            [
                "old:app_start",
                "old:play_start",
                "old:play_end",
                "old:app_end",
                "new:app_start"
            ]
        );
    }
}
