//! Shared data model and wire format for the robot joint pub/sub binaries.
//!
//! [`JointAngles`] and [`RobotState`] are the wire types serialized as JSON
//! over a ZMQ PUB/SUB socket by `bin/publisher.rs` (or the GUI publisher) and
//! decoded by `bin/subscriber.rs`.
//!
//! The framing itself lives here too — [`encode`] and [`decode`] are the single
//! definition of the `"{topic} {json}"` frame, so publishers and subscribers
//! cannot drift apart.
//!
//! [`JointControl`] plus the slider helpers ([`joint_name_matches_suffix`],
//! [`set_joint_value`], [`set_joint_fraction_of_range`]) are pure logic shared
//! with the GUI publisher and are testable without native MuJoCo.

use serde::{Deserialize, Serialize};

/// Joint angle data sampled from a single robot joint at a point in time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JointAngles {
    /// Monotonic publisher-side sequence number (not wall-clock).
    pub seq: u64,
    /// Human-readable joint identifier (e.g. `"L/i1_MCP"`).
    pub joint_name: String,
    /// Joint angle in radians.
    pub angle_rad: f64,
    /// Joint angular velocity in rad/s.
    pub velocity: f64,
    /// Joint torque in N·m.
    pub torque: f64,
}

/// Snapshot of every joint on a single robot at a point in time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RobotState {
    /// Monotonic publisher-side sequence number (not wall-clock).
    pub seq: u64,
    /// Stable identifier for the publishing robot.
    pub robot_id: String,
    /// One [`JointAngles`] entry per joint, in publisher-defined order.
    pub joints: Vec<JointAngles>,
}

/// Encode one ZMQ frame as `"{topic} {json}"`.
///
/// This is the only place the wire framing is defined; use it from every
/// publisher so a format change cannot desynchronize them.
pub fn encode(topic: &str, state: &RobotState) -> serde_json::Result<String> {
    Ok(format!("{topic} {}", serde_json::to_string(state)?))
}

/// Decode one ZMQ frame produced by [`encode`].
///
/// Returns `None` when the frame is not addressed to `topic` (ZMQ SUB filters
/// by prefix, so a subscriber can legitimately see sibling topics), and
/// `Some(Err(..))` when the topic matched but the JSON payload was invalid.
pub fn decode(topic: &str, frame: &str) -> Option<serde_json::Result<RobotState>> {
    let (frame_topic, json) = frame.split_once(' ')?;
    (frame_topic == topic).then(|| serde_json::from_str(json))
}

/// One slider-controlled joint: current value plus the range it is clamped to.
#[derive(Debug, Clone)]
pub struct JointControl {
    /// Joint name exactly as it appears in the MJCF model.
    pub name: String,
    /// Current commanded angle in radians.
    pub value_rad: f64,
    /// Lower limit in radians.
    pub min_rad: f64,
    /// Upper limit in radians.
    pub max_rad: f64,
    /// Value at the previous publish, used to derive velocity.
    pub last_sent_value_rad: f64,
}

/// Returns true if `full` equals `token` or ends with `"/{token}"`.
///
/// The `/` boundary is what makes this safe: `"thumb_i1_MCP"` must NOT match
/// the token `"i1_MCP"`, or a preset would silently drive the wrong joint on
/// models whose joint names share a suffix.
pub fn joint_name_matches_suffix(full: &str, token: &str) -> bool {
    full == token
        || (full.len() > token.len()
            && full.ends_with(token)
            && full.as_bytes()[full.len() - token.len() - 1] == b'/')
}

/// Set every joint matching `token` to `target_rad`, clamped to its range.
pub fn set_joint_value(joints: &mut [JointControl], token: &str, target_rad: f64) {
    for j in joints {
        if joint_name_matches_suffix(&j.name, token) {
            let v = target_rad.clamp(j.min_rad, j.max_rad);
            j.value_rad = v;
            j.last_sent_value_rad = v;
        }
    }
}

/// Set every joint matching `token` to a fraction of its range.
///
/// `fraction` is clamped to `[0.0, 1.0]`: `0.0` is `min_rad`, `1.0` is `max_rad`.
pub fn set_joint_fraction_of_range(joints: &mut [JointControl], token: &str, fraction: f64) {
    let f = fraction.clamp(0.0, 1.0);
    for j in joints {
        if joint_name_matches_suffix(&j.name, token) {
            let v = (j.min_rad + f * (j.max_rad - j.min_rad)).clamp(j.min_rad, j.max_rad);
            j.value_rad = v;
            j.last_sent_value_rad = v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> RobotState {
        RobotState {
            seq: 7,
            robot_id: "pro_hand".to_string(),
            joints: vec![JointAngles {
                seq: 7,
                joint_name: "L/i1_MCP".to_string(),
                angle_rad: 0.25,
                velocity: -1.5,
                torque: 0.0,
            }],
        }
    }

    fn control(name: &str, min_rad: f64, max_rad: f64) -> JointControl {
        JointControl {
            name: name.to_string(),
            value_rad: 0.0,
            min_rad,
            max_rad,
            last_sent_value_rad: 0.0,
        }
    }

    #[test]
    fn encode_decode_round_trip() {
        let state = sample_state();
        let frame = encode("robot_joints", &state).expect("encode");

        // Literal wire-format assertion: a round trip alone stays green when
        // `encode`/`decode` change together (e.g. the `timestamp` -> `seq`
        // rename), which is exactly the break that desyncs an old peer.
        assert_eq!(
            frame,
            r#"robot_joints {"seq":7,"robot_id":"pro_hand","joints":[{"seq":7,"joint_name":"L/i1_MCP","angle_rad":0.25,"velocity":-1.5,"torque":0.0}]}"#
        );

        let decoded = decode("robot_joints", &frame)
            .expect("topic matches")
            .expect("valid json");

        assert_eq!(decoded.seq, state.seq);
        assert_eq!(decoded.robot_id, state.robot_id);
        assert_eq!(decoded.joints.len(), 1);
        assert_eq!(decoded.joints[0].joint_name, "L/i1_MCP");
        assert_eq!(decoded.joints[0].angle_rad, 0.25);
        assert_eq!(decoded.joints[0].velocity, -1.5);
    }

    #[test]
    fn decode_rejects_other_topic() {
        let frame = encode("robot_joints", &sample_state()).expect("encode");
        assert!(decode("other_topic", &frame).is_none());
        assert!(decode("robot_joints", "no_space_so_no_frame").is_none());
    }

    #[test]
    fn decode_reports_malformed_payload_on_matching_topic() {
        assert!(decode("robot_joints", "robot_joints {not json}").is_some_and(|r| r.is_err()));
    }

    #[test]
    fn suffix_match_respects_token_boundary() {
        assert!(joint_name_matches_suffix("L/i1_MCP", "i1_MCP"));
        assert!(joint_name_matches_suffix("i1_MCP", "i1_MCP"));
        // Regression: unbounded `ends_with` used to match these.
        assert!(!joint_name_matches_suffix("thumb_i1_MCP", "i1_MCP"));
        assert!(!joint_name_matches_suffix("xi1_MCP", "i1_MCP"));
        assert!(!joint_name_matches_suffix("i1_MC", "i1_MCP"));
    }

    #[test]
    fn fraction_of_range_maps_endpoints_and_midpoint() {
        let mut joints = vec![control("L/i1_MCP", -0.5, 1.5)];

        set_joint_fraction_of_range(&mut joints, "i1_MCP", 0.0);
        assert_eq!(joints[0].value_rad, -0.5);

        set_joint_fraction_of_range(&mut joints, "i1_MCP", 0.5);
        assert_eq!(joints[0].value_rad, 0.5);

        set_joint_fraction_of_range(&mut joints, "i1_MCP", 1.0);
        assert_eq!(joints[0].value_rad, 1.5);
        // last_sent is synced so preset jumps publish ~zero velocity.
        assert_eq!(joints[0].last_sent_value_rad, 1.5);
    }

    #[test]
    fn set_joint_value_clamps_to_range() {
        let mut joints = vec![control("L/i1_MCP", -0.5, 1.5)];
        set_joint_value(&mut joints, "i1_MCP", 99.0);
        assert_eq!(joints[0].value_rad, 1.5);
        set_joint_value(&mut joints, "i1_MCP", -99.0);
        assert_eq!(joints[0].value_rad, -0.5);
    }
}
