//! Stage manifest and deterministic fixed-tick playback.
//!
//! Self-contained on purpose: only `serde` and `std`. The exporter ships this file
//! verbatim as `src/stage.rs` of an exported stage crate, so a replay outside Asset
//! Studio runs the exact code the editor previews with.
//!
//! Determinism: the simulation advances in whole ticks and never reads a clock. Every
//! value is rounded to 1/1000 after each tick, and the same stage manifest (seed, tick
//! rate, initial state, action order) always yields the same frames and digest.
//!
// ponytail: motion follows authored paths and obstacles are axis-aligned collision
// bounds. A full physics engine becomes necessary only when real gameplay simulation
// (forces, stacking, sliding) needs it, not for planning and preview.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const STAGE_SCHEMA_VERSION: u32 = 1;
/// Upper bound on a stage's length (two minutes at 60 ticks per second).
pub const MAX_TICKS: u32 = 7200;
/// Samples taken along a path when checking it against obstacles.
const PATH_SAMPLES: u32 = 48;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

/// A rectangle. In `Obstacle::collision_bounds` it is relative to the obstacle's origin.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    pub fn contains(&self, point: Point) -> bool {
        point.x > self.x
            && point.x < self.x + self.width
            && point.y > self.y
            && point.y < self.y + self.height
    }

    pub fn expanded(&self, margin: f64) -> Bounds {
        Bounds {
            x: self.x - margin,
            y: self.y - margin,
            width: self.width + 2.0 * margin,
            height: self.height + 2.0 * margin,
        }
    }
}

/// Origin is the bottom-centre ("feet") of the sprite. Rotation in degrees.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct StageTransform {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale: f64,
}

impl Default for StageTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
        }
    }
}

/// Another actor carried by this one from the first tick.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StageAttachment {
    pub actor_id: String,
    pub slot: String,
    pub offset: Point,
}

/// A stage only references assets by stable id and version; it never copies a manifest.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Actor {
    pub id: String,
    pub asset_id: String,
    pub asset_version: u32,
    pub variant_id: Option<String>,
    pub transform: StageTransform,
    pub layer: i32,
    pub attachments: Vec<StageAttachment>,
}

/// A prop that also blocks paths.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Obstacle {
    pub id: String,
    pub asset_id: String,
    pub asset_version: u32,
    pub transform: StageTransform,
    pub layer: i32,
    pub collision_bounds: Bounds,
}

impl Obstacle {
    pub fn world_bounds(&self) -> Bounds {
        let scale = self.transform.scale;
        Bounds {
            x: self.transform.x + self.collision_bounds.x * scale,
            y: self.transform.y + self.collision_bounds.y * scale,
            width: self.collision_bounds.width * scale,
            height: self.collision_bounds.height * scale,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    #[default]
    Move,
    Jump,
    Wait,
    Turn,
    PlayAnimation,
    Interact,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    #[default]
    Line,
    Waypoints,
    Bezier,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl Easing {
    /// Polynomial easings only, so results do not depend on a platform math library.
    pub fn apply(self, t: f64) -> f64 {
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Parameters {
    /// `play_animation`: clip name.
    pub clip: String,
    /// `turn`: target rotation in degrees, used when there is no target actor.
    pub degrees: f64,
    /// `interact`: `use`, `pick_up`, `put_down` or `pass`.
    pub interaction: String,
    /// `jump`: required distance between the arc and any obstacle.
    pub clearance: f64,
    /// `move`: rotate the actor to face along the path.
    pub orient_to_path: bool,
}

/// One planned action. An action starts where the actor is when it begins, so its
/// `control_points` list only what comes after the start:
/// - `move` + `line`: `[end]`
/// - `move` + `waypoints`: `[waypoint.., end]`
/// - `move` + `bezier`: `[control_1, control_2, end]`
/// - `jump`: `[apex]` (straight up and back down) or `[apex, end]`
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Action {
    pub id: String,
    #[serde(rename = "type")]
    pub action_type: ActionType,
    /// Earliest tick this action may start. It also waits for the previous action in its track.
    pub start_tick: u32,
    pub duration_ticks: u32,
    pub path: PathKind,
    pub control_points: Vec<Point>,
    pub easing: Easing,
    pub target_actor_id: Option<String>,
    pub target_asset_id: Option<String>,
    pub parameters: Parameters,
}

/// The ordered action sequence of one actor. Tracks of different actors run in parallel.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Track {
    pub actor_id: String,
    pub actions: Vec<Action>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ActorState {
    pub actor_id: String,
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale: f64,
    pub animation: String,
    pub animation_tick: u32,
    pub action_id: Option<String>,
    pub held_by: Option<String>,
    pub airborne: bool,
}

/// Recorded when a stage is saved; a replay must reproduce it exactly.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FinalState {
    pub total_ticks: u32,
    pub digest: String,
    pub actors: Vec<ActorState>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Stage {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: u32,
    pub dimensions: Size,
    pub background: String,
    pub tick_rate: u32,
    pub seed: u32,
    pub actors: Vec<Actor>,
    pub obstacles: Vec<Obstacle>,
    pub tracks: Vec<Track>,
    pub final_state: Option<FinalState>,
    pub created_at: String,
    pub updated_at: String,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            schema_version: STAGE_SCHEMA_VERSION,
            id: String::new(),
            name: String::new(),
            version: 0,
            dimensions: Size::default(),
            background: "checkerboard".to_string(),
            tick_rate: 30,
            seed: 1,
            actors: Vec::new(),
            obstacles: Vec::new(),
            tracks: Vec::new(),
            final_state: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageError {
    NameRequired,
    TickRate(u32),
    Dimensions,
    DuplicateActor(String),
    UnknownActor(String),
    TooLong(u32),
}

impl std::fmt::Display for StageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StageError::NameRequired => write!(f, "stage name is required"),
            StageError::TickRate(rate) => write!(f, "tick rate {rate} is outside 1..=240"),
            StageError::Dimensions => write!(f, "stage dimensions must be between 1 and 16384"),
            StageError::DuplicateActor(id) => {
                write!(f, "actor or obstacle id `{id}` is used twice")
            }
            StageError::UnknownActor(id) => write!(f, "track refers to unknown actor `{id}`"),
            StageError::TooLong(ticks) => {
                write!(f, "stage runs {ticks} ticks; the limit is {MAX_TICKS}")
            }
        }
    }
}

impl std::error::Error for StageError {}

impl Stage {
    /// Structural validation. Must pass before a stage is stored, simulated or exported.
    pub fn check(&self) -> Result<(), StageError> {
        if self.name.trim().is_empty() {
            return Err(StageError::NameRequired);
        }
        if !(1..=240).contains(&self.tick_rate) {
            return Err(StageError::TickRate(self.tick_rate));
        }
        let valid = |side: f64| (1.0..=16384.0).contains(&side);
        if !valid(self.dimensions.width) || !valid(self.dimensions.height) {
            return Err(StageError::Dimensions);
        }
        let mut ids: Vec<&str> = self
            .actors
            .iter()
            .map(|a| a.id.as_str())
            .chain(self.obstacles.iter().map(|o| o.id.as_str()))
            .collect();
        ids.sort_unstable();
        if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(StageError::DuplicateActor(pair[0].to_string()));
        }
        for track in &self.tracks {
            if !self.actors.iter().any(|actor| actor.id == track.actor_id) {
                return Err(StageError::UnknownActor(track.actor_id.clone()));
            }
        }
        let total = self.total_ticks();
        if total > MAX_TICKS {
            return Err(StageError::TooLong(total));
        }
        Ok(())
    }

    /// `(start, end)` tick of every action, per track.
    pub fn schedule(&self) -> Vec<Vec<(u32, u32)>> {
        self.tracks
            .iter()
            .map(|track| {
                let mut cursor = 0u32;
                track
                    .actions
                    .iter()
                    .map(|action| {
                        let start = cursor.max(action.start_tick);
                        cursor = start.saturating_add(action.duration_ticks);
                        (start, cursor)
                    })
                    .collect()
            })
            .collect()
    }

    pub fn total_ticks(&self) -> u32 {
        self.schedule()
            .iter()
            .filter_map(|track| track.last().map(|(_, end)| *end))
            .max()
            .unwrap_or(0)
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
    }
}

fn distance(a: Point, b: Point) -> f64 {
    ((b.x - a.x) * (b.x - a.x) + (b.y - a.y) * (b.y - a.y)).sqrt()
}

/// Quadratic curve from `start` to `end` that passes through `apex` at its midpoint.
fn arc(start: Point, apex: Point, end: Point, t: f64) -> Point {
    let control = Point {
        x: 2.0 * apex.x - (start.x + end.x) / 2.0,
        y: 2.0 * apex.y - (start.y + end.y) / 2.0,
    };
    lerp(lerp(start, control, t), lerp(control, end, t), t)
}

fn polyline(points: &[Point], t: f64) -> Point {
    let total: f64 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    if total == 0.0 {
        return points[points.len() - 1];
    }
    let mut remaining = total * t;
    for pair in points.windows(2) {
        let length = distance(pair[0], pair[1]);
        if remaining <= length && length > 0.0 {
            return lerp(pair[0], pair[1], remaining / length);
        }
        remaining -= length;
    }
    points[points.len() - 1]
}

/// Position along an action's path at progress `t` (0..=1, already eased).
pub fn path_position(action: &Action, start: Point, t: f64) -> Point {
    let points = &action.control_points;
    match action.action_type {
        ActionType::Jump => match points.as_slice() {
            [] => start,
            [apex] => arc(start, *apex, start, t),
            [apex, end, ..] => arc(start, *apex, *end, t),
        },
        ActionType::Move => match (action.path, points.as_slice()) {
            (_, []) => start,
            (PathKind::Bezier, [c1, c2, end, ..]) => {
                let (a, b, c) = (lerp(start, *c1, t), lerp(*c1, *c2, t), lerp(*c2, *end, t));
                lerp(lerp(a, b, t), lerp(b, c, t), t)
            }
            (PathKind::Bezier, [control, end]) => {
                lerp(lerp(start, *control, t), lerp(*control, *end, t), t)
            }
            (PathKind::Line, [.., end]) => lerp(start, *end, t),
            (_, rest) => {
                let mut all = Vec::with_capacity(rest.len() + 1);
                all.push(start);
                all.extend_from_slice(rest);
                polyline(&all, t)
            }
        },
        _ => start,
    }
}

fn path_length(action: &Action, start: Point) -> f64 {
    let mut length = 0.0;
    let mut previous = start;
    for step in 1..=PATH_SAMPLES {
        let point = path_position(action, start, step as f64 / PATH_SAMPLES as f64);
        length += distance(previous, point);
        previous = point;
    }
    round3(length)
}

fn heading(from: Point, to: Point) -> Option<f64> {
    if from == to {
        return None;
    }
    Some(round3((to.y - from.y).atan2(to.x - from.x).to_degrees()))
}

/// Shortest signed rotation from `from` to `to`, in degrees.
fn turn_delta(from: f64, to: f64) -> f64 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// splitmix64: the seed decides each actor's idle phase, so idle loops are not in lockstep.
fn mix(seed: u32, index: usize) -> u32 {
    let mut z = (seed as u64) ^ ((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) % 16) as u32
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Frame {
    pub tick: u32,
    pub actors: Vec<ActorState>,
}

/// Where an action actually started and ended once its predecessors ran.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResolvedAction {
    pub actor_id: String,
    pub action_id: String,
    pub start_tick: u32,
    pub end_tick: u32,
    pub start: Point,
    pub end: Point,
    pub length: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    ArcIntersectsObstacle,
    InsufficientClearance,
    LandingInCollision,
    PathIntersectsObstacle,
    AnimationUnavailable,
    MissingTarget,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StageWarning {
    pub code: WarningCode,
    pub actor_id: String,
    pub action_id: String,
    /// Obstacle id, clip name or target id the warning is about.
    pub subject: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Simulation {
    pub tick_rate: u32,
    pub total_ticks: u32,
    pub frames: Vec<Frame>,
    pub resolved: Vec<ResolvedAction>,
    pub warnings: Vec<StageWarning>,
    pub digest: String,
}

impl Simulation {
    pub fn final_state(&self) -> FinalState {
        FinalState {
            total_ticks: self.total_ticks,
            digest: self.digest.clone(),
            actors: self
                .frames
                .last()
                .map(|frame| frame.actors.clone())
                .unwrap_or_default(),
        }
    }
}

struct Origin {
    position: Point,
    rotation: f64,
}

/// Steps a stage one tick at a time. `Simulator::new` yields tick 0 (the initial state);
/// each `step` advances exactly one tick, independent of any presentation frame rate.
pub struct Simulator<'a> {
    stage: &'a Stage,
    schedule: Vec<Vec<(u32, u32)>>,
    total_ticks: u32,
    tick: u32,
    states: Vec<ActorState>,
    index: BTreeMap<&'a str, usize>,
    idle_phase: Vec<u32>,
    hold_offset: Vec<Point>,
    cursor: Vec<usize>,
    origin: Vec<Option<Origin>>,
    resolved: Vec<ResolvedAction>,
}

impl<'a> Simulator<'a> {
    pub fn new(stage: &'a Stage) -> Result<Self, StageError> {
        stage.check()?;
        let index: BTreeMap<&str, usize> = stage
            .actors
            .iter()
            .enumerate()
            .map(|(i, actor)| (actor.id.as_str(), i))
            .collect();
        let mut states: Vec<ActorState> = stage
            .actors
            .iter()
            .map(|actor| ActorState {
                actor_id: actor.id.clone(),
                x: actor.transform.x,
                y: actor.transform.y,
                rotation: actor.transform.rotation,
                scale: actor.transform.scale,
                ..ActorState::default()
            })
            .collect();
        let mut hold_offset = vec![Point::default(); states.len()];
        for actor in &stage.actors {
            for attachment in &actor.attachments {
                if let Some(&held) = index.get(attachment.actor_id.as_str()) {
                    states[held].held_by = Some(actor.id.clone());
                    hold_offset[held] = attachment.offset;
                }
            }
        }
        let schedule = stage.schedule();
        let mut simulator = Self {
            stage,
            total_ticks: stage.total_ticks(),
            schedule,
            tick: 0,
            idle_phase: (0..states.len()).map(|i| mix(stage.seed, i)).collect(),
            states,
            index,
            hold_offset,
            cursor: vec![0; stage.tracks.len()],
            origin: stage.tracks.iter().map(|_| None).collect(),
            resolved: Vec::new(),
        };
        simulator.apply();
        Ok(simulator)
    }

    pub fn tick(&self) -> u32 {
        self.tick
    }

    pub fn total_ticks(&self) -> u32 {
        self.total_ticks
    }

    pub fn finished(&self) -> bool {
        self.tick >= self.total_ticks
    }

    pub fn frame(&self) -> Frame {
        Frame {
            tick: self.tick,
            actors: self.states.clone(),
        }
    }

    /// Advances exactly one tick and returns the new frame.
    pub fn step(&mut self) -> Frame {
        self.tick += 1;
        self.apply();
        self.frame()
    }

    fn apply(&mut self) {
        let tick = self.tick;
        for (i, state) in self.states.iter_mut().enumerate() {
            state.animation = "idle".to_string();
            state.animation_tick = tick + self.idle_phase[i];
            state.action_id = None;
            state.airborne = false;
        }
        let stage = self.stage;
        for track_index in 0..stage.tracks.len() {
            let track = &stage.tracks[track_index];
            let Some(&actor) = self.index.get(track.actor_id.as_str()) else {
                continue;
            };
            while let Some(action) = track.actions.get(self.cursor[track_index]) {
                let (start, end) = self.schedule[track_index][self.cursor[track_index]];
                let instant = start == end;
                if tick < start || (tick == start && !instant) {
                    break;
                }
                let state = &self.states[actor];
                let origin = self.origin[track_index].get_or_insert(Origin {
                    position: Point {
                        x: state.x,
                        y: state.y,
                    },
                    rotation: state.rotation,
                });
                let (from, from_rotation) = (origin.position, origin.rotation);
                let progress = if instant {
                    1.0
                } else {
                    ((tick - start) as f64 / (end - start) as f64).min(1.0)
                };
                self.perform(actor, action, from, from_rotation, progress, tick - start);
                if tick < end {
                    break;
                }
                self.finish(actor, action);
                let state = &self.states[actor];
                self.resolved.push(ResolvedAction {
                    actor_id: track.actor_id.clone(),
                    action_id: action.id.clone(),
                    start_tick: start,
                    end_tick: end,
                    start: from,
                    end: Point {
                        x: state.x,
                        y: state.y,
                    },
                    length: path_length(action, from),
                });
                self.origin[track_index] = None;
                self.cursor[track_index] += 1;
            }
        }
        // Carried actors follow their holder; two passes cover a holder that is itself carried.
        for _ in 0..2 {
            for i in 0..self.states.len() {
                let holder = self.states[i]
                    .held_by
                    .as_deref()
                    .and_then(|id| self.index.get(id).copied());
                if let Some(holder) = holder {
                    self.states[i].x = self.states[holder].x + self.hold_offset[i].x;
                    self.states[i].y = self.states[holder].y + self.hold_offset[i].y;
                }
            }
        }
        for state in &mut self.states {
            state.x = round3(state.x);
            state.y = round3(state.y);
            state.rotation = round3(state.rotation);
        }
    }

    fn perform(
        &mut self,
        actor: usize,
        action: &Action,
        from: Point,
        from_rotation: f64,
        progress: f64,
        elapsed: u32,
    ) {
        let eased = action.easing.apply(progress);
        let target = action
            .target_actor_id
            .as_deref()
            .and_then(|id| self.index.get(id).copied());
        let target_position = target.map(|i| Point {
            x: self.states[i].x,
            y: self.states[i].y,
        });
        let state = &mut self.states[actor];
        state.action_id = Some(action.id.clone());
        match action.action_type {
            ActionType::Move | ActionType::Jump => {
                let previous = Point {
                    x: state.x,
                    y: state.y,
                };
                let next = path_position(action, from, eased);
                state.x = next.x;
                state.y = next.y;
                if action.action_type == ActionType::Jump {
                    state.animation = "jump".to_string();
                    state.airborne = progress < 1.0;
                } else {
                    state.animation = "walk".to_string();
                    if action.parameters.orient_to_path
                        && let Some(degrees) = heading(previous, next)
                    {
                        state.rotation = degrees;
                    }
                }
            }
            ActionType::Wait => {}
            ActionType::Turn => {
                let here = Point {
                    x: state.x,
                    y: state.y,
                };
                let goal = target_position
                    .and_then(|there| heading(here, there))
                    .unwrap_or(action.parameters.degrees);
                state.rotation = from_rotation + turn_delta(from_rotation, goal) * eased;
            }
            ActionType::PlayAnimation => {
                if !action.parameters.clip.is_empty() {
                    state.animation = action.parameters.clip.clone();
                }
                state.animation_tick = elapsed;
            }
            ActionType::Interact => {
                state.animation = "interact".to_string();
                state.animation_tick = elapsed;
            }
        }
    }

    /// Effects that happen once, when an action completes.
    fn finish(&mut self, actor: usize, action: &Action) {
        if action.action_type != ActionType::Interact {
            return;
        }
        let Some(target) = action
            .target_actor_id
            .as_deref()
            .and_then(|id| self.index.get(id).copied())
        else {
            return;
        };
        if target == actor {
            return;
        }
        match action.parameters.interaction.as_str() {
            "pick_up" => {
                self.hold_offset[target] = Point {
                    x: self.states[target].x - self.states[actor].x,
                    y: self.states[target].y - self.states[actor].y,
                };
                self.states[target].held_by = Some(self.states[actor].actor_id.clone());
            }
            "put_down" => self.states[target].held_by = None,
            _ => {}
        }
    }
}

/// FNV-1a over every frame at 1/1000 precision.
fn digest(frames: &[Frame]) -> String {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
    };
    let fixed = |value: f64| ((value * 1000.0).round() as i64).to_le_bytes();
    for frame in frames {
        feed(&frame.tick.to_le_bytes());
        for actor in &frame.actors {
            feed(actor.actor_id.as_bytes());
            feed(&fixed(actor.x));
            feed(&fixed(actor.y));
            feed(&fixed(actor.rotation));
            feed(&fixed(actor.scale));
            feed(actor.animation.as_bytes());
            feed(&actor.animation_tick.to_le_bytes());
            feed(actor.held_by.as_deref().unwrap_or("-").as_bytes());
            feed(&[actor.airborne as u8]);
        }
    }
    format!("{hash:016x}")
}

fn path_warnings(
    stage: &Stage,
    simulation_resolved: &[ResolvedAction],
    warnings: &mut Vec<StageWarning>,
) {
    for resolved in simulation_resolved {
        let action = stage
            .tracks
            .iter()
            .filter(|track| track.actor_id == resolved.actor_id)
            .flat_map(|track| &track.actions)
            .find(|action| action.id == resolved.action_id);
        let Some(action) = action else { continue };
        let jump = action.action_type == ActionType::Jump;
        if !jump && action.action_type != ActionType::Move {
            continue;
        }
        let mut warn = |code: WarningCode, obstacle: &Obstacle| {
            warnings.push(StageWarning {
                code,
                actor_id: resolved.actor_id.clone(),
                action_id: action.id.clone(),
                subject: obstacle.id.clone(),
            });
        };
        for obstacle in &stage.obstacles {
            let bounds = obstacle.world_bounds();
            // A path may start beside or on an obstacle; only the travelled part is checked.
            let samples = (1..PATH_SAMPLES).map(|step| {
                path_position(action, resolved.start, step as f64 / PATH_SAMPLES as f64)
            });
            let samples: Vec<Point> = samples.collect();
            if bounds.contains(resolved.end) {
                warn(
                    if jump {
                        WarningCode::LandingInCollision
                    } else {
                        WarningCode::PathIntersectsObstacle
                    },
                    obstacle,
                );
            } else if samples.iter().any(|point| bounds.contains(*point)) {
                warn(
                    if jump {
                        WarningCode::ArcIntersectsObstacle
                    } else {
                        WarningCode::PathIntersectsObstacle
                    },
                    obstacle,
                );
            } else if jump && action.parameters.clearance > 0.0 {
                let margin = bounds.expanded(action.parameters.clearance);
                if samples.iter().any(|point| margin.contains(*point)) {
                    warn(WarningCode::InsufficientClearance, obstacle);
                }
            }
        }
    }
}

/// Runs the whole stage. `capabilities` maps an actor id to the clips its asset can play;
/// an actor missing from the map is not checked.
pub fn simulate(
    stage: &Stage,
    capabilities: &BTreeMap<String, Vec<String>>,
) -> Result<Simulation, StageError> {
    let mut simulator = Simulator::new(stage)?;
    let mut frames = vec![simulator.frame()];
    while !simulator.finished() {
        frames.push(simulator.step());
    }

    let mut warnings = Vec::new();
    path_warnings(stage, &simulator.resolved, &mut warnings);
    for track in &stage.tracks {
        for action in &track.actions {
            let mut warn = |code: WarningCode, subject: &str| {
                warnings.push(StageWarning {
                    code,
                    actor_id: track.actor_id.clone(),
                    action_id: action.id.clone(),
                    subject: subject.to_string(),
                });
            };
            let needed = match action.action_type {
                ActionType::Jump => "jump",
                ActionType::PlayAnimation => action.parameters.clip.as_str(),
                _ => "",
            };
            if !needed.is_empty()
                && let Some(clips) = capabilities.get(&track.actor_id)
                && !clips.iter().any(|clip| clip == needed)
            {
                warn(WarningCode::AnimationUnavailable, needed);
            }
            if let Some(target) = &action.target_actor_id
                && !stage.actors.iter().any(|actor| &actor.id == target)
            {
                warn(WarningCode::MissingTarget, target);
            }
            if action.action_type == ActionType::Interact
                && action.target_actor_id.is_none()
                && action.target_asset_id.is_none()
            {
                warn(WarningCode::MissingTarget, "");
            }
        }
    }
    warnings.sort();
    warnings.dedup();

    Ok(Simulation {
        tick_rate: stage.tick_rate,
        total_ticks: simulator.total_ticks,
        digest: digest(&frames),
        frames,
        resolved: simulator.resolved,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: &str, x: f64, y: f64) -> Actor {
        Actor {
            id: id.into(),
            asset_id: format!("asset-{id}"),
            transform: StageTransform {
                x,
                y,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn action(id: &str, action_type: ActionType, duration: u32, points: &[(f64, f64)]) -> Action {
        Action {
            id: id.into(),
            action_type,
            duration_ticks: duration,
            control_points: points.iter().map(|(x, y)| Point { x: *x, y: *y }).collect(),
            ..Default::default()
        }
    }

    fn crate_at(x: f64, y: f64) -> Obstacle {
        Obstacle {
            id: "crate".into(),
            asset_id: "asset-crate".into(),
            transform: StageTransform {
                x,
                y,
                ..Default::default()
            },
            collision_bounds: Bounds {
                x: -32.0,
                y: -64.0,
                width: 64.0,
                height: 64.0,
            },
            ..Default::default()
        }
    }

    fn stage(tracks: Vec<Track>) -> Stage {
        Stage {
            id: "s".into(),
            name: "Test".into(),
            actors: vec![actor("hero", 100.0, 400.0), actor("box", 300.0, 400.0)],
            tracks,
            ..Default::default()
        }
    }

    fn run(stage: &Stage) -> Simulation {
        simulate(stage, &BTreeMap::new()).unwrap()
    }

    fn at(simulation: &Simulation, tick: usize, actor: usize) -> (f64, f64) {
        let state = &simulation.frames[tick].actors[actor];
        (state.x, state.y)
    }

    #[test]
    fn replay_is_identical() {
        let mut bezier = action(
            "m",
            ActionType::Move,
            30,
            &[(150.0, 250.0), (350.0, 250.0), (400.0, 400.0)],
        );
        bezier.path = PathKind::Bezier;
        bezier.easing = Easing::EaseInOut;
        let stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![
                bezier,
                action("j", ActionType::Jump, 20, &[(450.0, 300.0), (500.0, 400.0)]),
            ],
        }]);
        let first = run(&stage);
        let second = run(&stage);
        assert_eq!(first, second);
        assert_eq!(first.total_ticks, 50);
        assert_eq!(first.frames.len(), 51);
        assert_eq!(at(&first, 30, 0), (400.0, 400.0));
        assert_eq!(at(&first, 50, 0), (500.0, 400.0));

        let mut reseeded = stage.clone();
        reseeded.seed = 99;
        assert_ne!(run(&reseeded).digest, first.digest);
    }

    #[test]
    fn stepping_matches_the_full_run() {
        let stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![action("m", ActionType::Move, 10, &[(200.0, 400.0)])],
        }]);
        let full = run(&stage);
        let mut simulator = Simulator::new(&stage).unwrap();
        assert_eq!(simulator.frame(), full.frames[0]);
        for expected in &full.frames[1..] {
            assert_eq!(&simulator.step(), expected);
        }
        assert!(simulator.finished());
    }

    #[test]
    fn paths_line_waypoints_and_vertical_jump() {
        let mut waypoints = action("w", ActionType::Move, 20, &[(100.0, 300.0), (200.0, 300.0)]);
        waypoints.path = PathKind::Waypoints;
        let stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![
                waypoints,
                action("j", ActionType::Jump, 10, &[(200.0, 220.0)]),
            ],
        }]);
        let simulation = run(&stage);
        // Waypoints are travelled at constant speed: 100 up, then 100 right.
        assert_eq!(at(&simulation, 10, 0), (100.0, 300.0));
        assert_eq!(at(&simulation, 20, 0), (200.0, 300.0));
        // A one-point jump goes straight up through the apex and lands where it started.
        assert_eq!(at(&simulation, 25, 0), (200.0, 220.0));
        assert_eq!(at(&simulation, 30, 0), (200.0, 300.0));
        assert!(simulation.frames[25].actors[0].airborne);
        assert!(!simulation.frames[30].actors[0].airborne);
        assert_eq!(simulation.resolved[0].length, 200.0);
    }

    #[test]
    fn tracks_run_in_parallel_and_start_tick_delays() {
        let mut late = action("b", ActionType::Move, 10, &[(300.0, 300.0)]);
        late.start_tick = 20;
        let stage = stage(vec![
            Track {
                actor_id: "hero".into(),
                actions: vec![action("a", ActionType::Move, 10, &[(200.0, 400.0)])],
            },
            Track {
                actor_id: "box".into(),
                actions: vec![late],
            },
        ]);
        let simulation = run(&stage);
        assert_eq!(simulation.total_ticks, 30);
        assert_eq!(at(&simulation, 10, 0), (200.0, 400.0));
        assert_eq!(at(&simulation, 20, 1), (300.0, 400.0));
        assert_eq!(at(&simulation, 30, 1), (300.0, 300.0));
    }

    #[test]
    fn jump_warnings() {
        let mut stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![action(
                "j",
                ActionType::Jump,
                20,
                &[(200.0, 380.0), (300.0, 400.0)],
            )],
        }]);
        stage.actors.truncate(1);
        stage.obstacles = vec![crate_at(200.0, 400.0)];
        let codes = |stage: &Stage| {
            run(stage)
                .warnings
                .iter()
                .map(|w| w.code)
                .collect::<Vec<_>>()
        };

        // Too low: the arc passes through the crate.
        assert_eq!(codes(&stage), vec![WarningCode::ArcIntersectsObstacle]);

        // Dragging the apex above the crate clears it.
        stage.tracks[0].actions[0].control_points[0] = Point { x: 200.0, y: 250.0 };
        assert_eq!(codes(&stage), vec![]);

        // Clearing by a hair is not enough when clearance is required.
        stage.tracks[0].actions[0].control_points[0] = Point { x: 200.0, y: 320.0 };
        stage.tracks[0].actions[0].parameters.clearance = 20.0;
        assert_eq!(codes(&stage), vec![WarningCode::InsufficientClearance]);

        // Landing inside the crate.
        stage.tracks[0].actions[0].control_points =
            vec![Point { x: 150.0, y: 250.0 }, Point { x: 200.0, y: 380.0 }];
        assert_eq!(codes(&stage), vec![WarningCode::LandingInCollision]);
    }

    #[test]
    fn capability_and_target_warnings() {
        let mut play = action("p", ActionType::PlayAnimation, 10, &[]);
        play.parameters.clip = "attack".into();
        let mut interact = action("i", ActionType::Interact, 5, &[]);
        interact.target_actor_id = Some("ghost".into());
        let stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![
                play,
                action("j", ActionType::Jump, 10, &[(100.0, 300.0)]),
                interact,
            ],
        }]);
        let capabilities = BTreeMap::from([(
            "hero".to_string(),
            vec!["idle".to_string(), "jump".to_string()],
        )]);
        let simulation = simulate(&stage, &capabilities).unwrap();
        let found: Vec<(WarningCode, &str)> = simulation
            .warnings
            .iter()
            .map(|w| (w.code, w.subject.as_str()))
            .collect();
        assert_eq!(
            found,
            vec![
                (WarningCode::AnimationUnavailable, "attack"),
                (WarningCode::MissingTarget, "ghost")
            ]
        );
        assert_eq!(simulation.frames[5].actors[0].animation, "attack");
    }

    #[test]
    fn pick_up_carries_the_item_and_turn_faces_a_target() {
        let mut pick = action("p", ActionType::Interact, 5, &[]);
        pick.target_actor_id = Some("box".into());
        pick.parameters.interaction = "pick_up".into();
        let mut turn = action("t", ActionType::Turn, 10, &[]);
        turn.target_actor_id = Some("box".into());
        let mut drop = action("d", ActionType::Interact, 5, &[]);
        drop.target_actor_id = Some("box".into());
        drop.parameters.interaction = "put_down".into();
        let stage = stage(vec![Track {
            actor_id: "hero".into(),
            actions: vec![
                action("go", ActionType::Move, 10, &[(280.0, 400.0)]),
                pick,
                action("carry", ActionType::Move, 10, &[(500.0, 400.0)]),
                drop,
                action("back", ActionType::Move, 10, &[(400.0, 300.0)]),
                turn,
            ],
        }]);
        let simulation = run(&stage);
        assert_eq!(
            simulation.frames[15].actors[1].held_by.as_deref(),
            Some("hero")
        );
        assert_eq!(at(&simulation, 25, 1), (520.0, 400.0));
        assert_eq!(simulation.frames[30].actors[1].held_by, None);
        assert_eq!(at(&simulation, 40, 1), (520.0, 400.0));
        // Facing the box at (520, 400) from (400, 300): atan2(100, 120) in degrees.
        let last = simulation.frames.last().unwrap();
        assert_eq!(last.actors[0].rotation, 39.806);
    }

    #[test]
    fn rejects_broken_stages() {
        let mut broken = stage(vec![Track {
            actor_id: "nobody".into(),
            actions: vec![],
        }]);
        assert_eq!(
            broken.check(),
            Err(StageError::UnknownActor("nobody".into()))
        );
        broken.tracks.clear();
        broken.tick_rate = 0;
        assert_eq!(broken.check(), Err(StageError::TickRate(0)));
        broken.tick_rate = 30;
        broken.tracks = vec![Track {
            actor_id: "hero".into(),
            actions: vec![action("w", ActionType::Wait, MAX_TICKS + 1, &[])],
        }];
        assert_eq!(broken.check(), Err(StageError::TooLong(MAX_TICKS + 1)));
    }
}
