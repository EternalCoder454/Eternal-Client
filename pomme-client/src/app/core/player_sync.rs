//! Player input sent to the server, position corrections, and menu key repeat.

#[allow(unused_imports)]
use super::*;

#[derive(Default, PartialEq)]
pub struct PlayerInputState {
    pub(super) forward: bool,
    pub(super) backward: bool,
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) jump: bool,
    pub(super) shift: bool,
    pub(super) sprint: bool,
}

pub(super) fn player_input_state(
    input: &InputState,
    analog_move: glam::Vec2,
    sprint_key_down: bool,
) -> PlayerInputState {
    PlayerInputState {
        forward: input.action_held(Action::Forward) || analog_move.y > STICK_MOVEMENT_THRESHOLD,
        backward: input.action_held(Action::Backward) || analog_move.y < -STICK_MOVEMENT_THRESHOLD,
        left: input.action_held(Action::StrafeLeft) || analog_move.x > STICK_MOVEMENT_THRESHOLD,
        right: input.action_held(Action::StrafeRight) || analog_move.x < -STICK_MOVEMENT_THRESHOLD,
        jump: input.performing_action(Action::Jump),
        shift: input.performing_action(Action::Sneak),
        sprint: sprint_key_down,
    }
}

/// `base + value` for a relative field, `value` for an absolute one.
pub(super) fn resolve<T: Add<Output = T>>(base: T, is_relative: bool, value: T) -> T {
    if is_relative { base + value } else { value }
}

pub(super) fn resolve_corrected_look(
    current: LookDirection,
    y_rot: f32,
    x_rot: f32,
    relative_y: bool,
    relative_x: bool,
) -> LookDirection {
    // Vanilla `PositionMoveRotation.calculateAbsolute` clamps pitch before
    // `Entity.setXRot` applies its own modulo and clamp.
    LookDirection::new(
        resolve(current.y_rot_deg(), relative_y, y_rot),
        resolve(current.x_rot_deg(), relative_x, x_rot).clamp(-90.0, 90.0),
    )
}

pub(super) struct ResolvedPlayerCorrection {
    pub(super) position: Position,
    pub(super) prev_position: Position,
    pub(super) velocity: Velocity,
    pub(super) look_dir: LookDirection,
    pub(super) prev_look_dir: LookDirection,
}

/// `ServerboundMoveVehiclePacket.fromEntity`.
pub(super) fn move_vehicle_packet(vehicle: &eternal_game::entity::LivingEntity) -> Vec<u8> {
    pomme_protocol::wire::encode_move_vehicle(
        *vehicle.position,
        vehicle.body_y_rot_deg,
        vehicle.look_dir.x_rot_deg(),
        vehicle.on_ground,
    )
}

pub(super) fn resolve_player_position_correction(
    player: &LocalPlayer,
    change: &pomme_protocol::entity::PositionMoveRotation,
    relative: &pomme_protocol::entity::Relative,
    is_passenger: bool,
) -> Option<ResolvedPlayerCorrection> {
    if is_passenger {
        return None;
    }

    // Vanilla `setValuesFromPositionPacket` resolves the old pose through the
    // same `calculateAbsolute`.
    let resolve_position = |base: Position| {
        Position::new(
            resolve(base.x, relative.x, change.position.x),
            resolve(base.y, relative.y, change.position.y),
            resolve(base.z, relative.z, change.position.z),
        )
    };
    let resolve_look = |base| {
        resolve_corrected_look(
            base,
            change.y_rot,
            change.x_rot,
            relative.y_rot,
            relative.x_rot,
        )
    };
    let position = resolve_position(player.position);
    let prev_position = resolve_position(player.prev_position);
    let look_dir = resolve_look(player.look_dir);
    let prev_look_dir = resolve_look(player.prev_look_dir);

    let mut velocity = player.velocity;
    if relative.rotate_delta {
        let x_rot_delta = player.look_dir.x_rot_deg() - look_dir.x_rot_deg();
        let y_rot_delta = player.look_dir.y_rot_deg() - look_dir.y_rot_deg();
        velocity = velocity
            .x_rot(x_rot_delta.to_radians() as f64)
            .y_rot(y_rot_delta.to_radians() as f64);
    }
    velocity = Velocity::new(
        resolve(velocity.x, relative.delta_x, change.delta.x),
        resolve(velocity.y, relative.delta_y, change.delta.y),
        resolve(velocity.z, relative.delta_z, change.delta.z),
    );

    Some(ResolvedPlayerCorrection {
        position,
        prev_position,
        velocity,
        look_dir,
        prev_look_dir,
    })
}

pub(super) fn serverbound_player_input(state: &PlayerInputState) -> Input {
    Input {
        forward: state.forward,
        backward: state.backward,
        left: state.left,
        right: state.right,
        jump: state.jump,
        shift: state.shift,
        sprint: state.sprint,
    }
}

// GLFW's key-repeat shape, so a held DPad steps like a held arrow key
// instead of once per rendered frame.
pub(super) const MENU_REPEAT_DELAY: f32 = 0.4;
pub(super) const MENU_REPEAT_INTERVAL: f32 = 1.0 / 30.0;

/// Edge-plus-repeat stepping for a held direction. The gamepad exposes level
/// state only, which would step once per frame and tie the rate to the
/// framerate.
#[derive(Default)]
pub(super) struct RepeatStepper {
    pub(super) dir: i32,
    pub(super) countdown: f32,
}

impl RepeatStepper {
    pub(super) fn step(&mut self, dir: i32, dt: f32) -> i32 {
        if dir != self.dir {
            self.dir = dir;
            self.countdown = MENU_REPEAT_DELAY;
            // The press edge steps immediately; a release returns 0.
            return dir;
        }
        if dir == 0 {
            return 0;
        }
        self.countdown -= dt;
        let mut steps = 0;
        // `dt` is clamped against stalls by the app loop, so this is bounded.
        while self.countdown <= 0.0 {
            self.countdown += MENU_REPEAT_INTERVAL;
            steps += 1;
        }
        steps * dir
    }
}
