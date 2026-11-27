//! One connection to one viam-server, and the calls this app makes on it.
//!
//! This is the only place that touches Viam's Rust connection library and the old
//! gRPC stack it is built on (see `docs/learnings.md`), so the transport can be
//! replaced without touching anything that uses a [`Client`].

use std::collections::HashMap;
use std::time::Duration;

use viam_rust_utils::rpc::dial::{DialOptions, RPCCredentials, ViamChannel};

use crate::MachineError;
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::component::{
    arm, board, camera, encoder, gantry, inputcontroller, motor, servo, switch,
};
use crate::proto::viam::robot::v1 as robot;

/// The metadata key viam-server reads a session id from.
const SESSION_KEY: &str = "viam-sid";

/// The largest answer taken from viam-server: the most it accepts itself, and the most
/// Viam's own clients take. Tonic's own limit, 4 MiB, refuses the fake camera's point
/// cloud (see `docs/learnings.md`).
const MOST_MESSAGE_BYTES: usize = 1 << 25;

/// An API key for a machine, as Viam's app shows it: an id and the key itself.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey {
    /// The key's id, which says whose key it is. Not secret.
    pub id: String,
    /// The secret.
    pub key: String,
}

impl std::fmt::Debug for ApiKey {
    // Never print the secret, even in a log line or a failed assertion.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiKey")
            .field("id", &self.id)
            .field("key", &"…")
            .finish()
    }
}

/// A component or service on a machine, as viam-server names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceName {
    /// The kind of resource, as `namespace:type:subtype`: `rdk:component:motor`.
    pub api: String,
    /// The name given to it in the machine's configuration.
    pub name: String,
}

impl From<common::ResourceName> for ResourceName {
    fn from(name: common::ResourceName) -> Self {
        Self {
            api: format!("{}:{}:{}", name.namespace, name.r#type, name.subtype),
            name: name.name,
        }
    }
}

/// One picture from a camera, as the camera encoded it.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    /// Which of the camera's sensors took it, such as `color` or `depth`. A camera with
    /// one sensor may leave it empty.
    pub source: String,
    /// How it is encoded, such as `image/jpeg`. Viam's own depth format is
    /// `image/vnd.viam.dep`.
    pub mime: String,
    /// The encoded picture.
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Image {
    // A picture's bytes are of no use in a log line or a failed assertion.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("source", &self.source)
            .field("mime", &self.mime)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// A connection to one machine's viam-server.
///
/// Calls made after [`Client::start_session`] belong to that session, so viam-server
/// stops whatever they set moving if the session's heartbeats stop.
#[derive(Clone)]
pub struct Client {
    channel: ViamChannel,
    session: Option<tonic::metadata::AsciiMetadataValue>,
    timeout: Duration,
    address: String,
}

impl Client {
    /// Connects to the viam-server at `address` (`host:port`) with no credentials,
    /// giving up after `timeout`. Each call made later gets the same limit. See
    /// [`Client::connect`].
    pub async fn dial(address: &str, timeout: Duration) -> Result<Self, MachineError> {
        Self::connect(address, None, timeout).await
    }

    /// Connects to the viam-server at `address`, presenting `key` if given, and gives
    /// up after `timeout`. Each call made later gets the same limit.
    ///
    /// TLS is tried first and plain gRPC second, so a machine set up through Viam's
    /// cloud and one run from a local configuration file both work. A cloud address
    /// (`name-main.abc123.viam.cloud`) is looked for on the local network by mDNS, which
    /// is how a machine is reached with no internet. Only direct gRPC is used, never
    /// WebRTC through Viam's cloud.
    pub async fn connect(
        address: &str,
        key: Option<&ApiKey>,
        timeout: Duration,
    ) -> Result<Self, MachineError> {
        let builder = DialOptions::builder().uri(address);
        let dial = async {
            match key {
                Some(key) => {
                    builder
                        .with_credentials(RPCCredentials::new(
                            Some(key.id.clone()),
                            "api-key".to_owned(),
                            key.key.clone(),
                        ))
                        .allow_downgrade()
                        .disable_webrtc()
                        .connect()
                        .await
                }
                None => {
                    builder
                        .without_credentials()
                        .allow_downgrade()
                        .disable_webrtc()
                        .connect()
                        .await
                }
            }
        };
        let channel = tokio::time::timeout(timeout, dial)
            .await
            .map_err(|_| MachineError::TimedOut {
                what: format!("connecting to {address}"),
            })?
            .map_err(|error| dial_error(address, &format!("{error:#}"), key.is_some()))?;
        Ok(Self {
            channel,
            session: None,
            timeout,
            address: address.to_owned(),
        })
    }

    /// The same connection, with each call given up on after `timeout`.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Starts a session, or carries on the one called `resume` if viam-server still
    /// has it, and returns how long viam-server waits for a heartbeat before it ends
    /// the session and stops what it moved.
    pub async fn start_session(&mut self, resume: &str) -> Result<Duration, MachineError> {
        let reply: robot::StartSessionResponse = self
            .call(
                "/viam.robot.v1.RobotService/StartSession",
                robot::StartSessionRequest {
                    resume: resume.to_owned(),
                },
            )
            .await?;
        let window = reply.heartbeat_window.unwrap_or_default();
        let window = Duration::new(
            u64::try_from(window.seconds).unwrap_or(0),
            u32::try_from(window.nanos).unwrap_or(0),
        );
        self.session = Some(reply.id.parse().map_err(|_| MachineError::Protocol {
            what: "viam-server sent a session id that cannot be sent back".to_owned(),
        })?);
        Ok(window)
    }

    /// This connection, making its calls in `other`'s session, so that what it sets
    /// moving, and its heartbeats, count for that session.
    #[must_use]
    pub fn in_session_of(mut self, other: &Self) -> Self {
        self.session.clone_from(&other.session);
        self
    }

    /// The id of this client's session, if one was started.
    pub fn session(&self) -> Option<&str> {
        self.session.as_ref().and_then(|id| id.to_str().ok())
    }

    /// Tells viam-server this client is still here.
    pub async fn heartbeat(&self) -> Result<(), MachineError> {
        let id = self.session().unwrap_or_default().to_owned();
        let _: robot::SendSessionHeartbeatResponse = self
            .call(
                "/viam.robot.v1.RobotService/SendSessionHeartbeat",
                robot::SendSessionHeartbeatRequest { id },
            )
            .await?;
        Ok(())
    }

    /// The ids of the sessions viam-server is keeping alive.
    pub async fn sessions(&self) -> Result<Vec<String>, MachineError> {
        let reply: robot::GetSessionsResponse = self
            .call(
                "/viam.robot.v1.RobotService/GetSessions",
                robot::GetSessionsRequest {},
            )
            .await?;
        Ok(reply.sessions.into_iter().map(|s| s.id).collect())
    }

    /// Everything on the machine, in order of kind, then name.
    pub async fn resource_names(&self) -> Result<Vec<ResourceName>, MachineError> {
        let reply: robot::ResourceNamesResponse = self
            .call(
                "/viam.robot.v1.RobotService/ResourceNames",
                robot::ResourceNamesRequest {},
            )
            .await?;
        let mut names: Vec<ResourceName> = reply
            .resources
            .into_iter()
            .map(ResourceName::from)
            .collect();
        names.sort();
        Ok(names)
    }

    /// How each component, service and module on the machine stands, as viam-server
    /// tells it. Fails on a viam-server too old to say.
    pub async fn health(&self) -> Result<crate::Health, MachineError> {
        crate::Health::of(self).await
    }

    /// Stops every component on the machine that can move.
    pub async fn stop_all(&self) -> Result<(), MachineError> {
        let _: robot::StopAllResponse = self
            .call(
                "/viam.robot.v1.RobotService/StopAll",
                robot::StopAllRequest { extra: Vec::new() },
            )
            .await?;
        Ok(())
    }

    /// The readings of a sensor, movement sensor or power sensor. `service` is the
    /// gRPC service of its kind, such as `viam.component.sensor.v1.SensorService`.
    pub(crate) async fn readings(
        &self,
        service: &str,
        name: &str,
    ) -> Result<HashMap<String, prost_types::Value>, MachineError> {
        let reply: common::GetReadingsResponse = self
            .call_dynamic(
                format!("/{service}/GetReadings"),
                common::GetReadingsRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.readings)
    }

    /// Where a SLAM service says it is in its map: millimetres and a turn.
    pub(crate) async fn slam_position(&self, name: &str) -> Result<common::Pose, MachineError> {
        let reply: SlamPositionResponse = self
            .call_dynamic(
                "/viam.service.slam.v1.SLAMService/GetPosition".to_owned(),
                SlamPositionRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(reply.pose.unwrap_or_default())
    }

    /// How far a motor has turned from its home, in revolutions.
    pub(crate) async fn motor_position(&self, name: &str) -> Result<f64, MachineError> {
        let reply: motor::v1::GetPositionResponse = self
            .call(
                "/viam.component.motor.v1.MotorService/GetPosition",
                motor::v1::GetPositionRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.position)
    }

    /// The share of power last asked of a motor, from -1 to 1.
    pub(crate) async fn motor_power(&self, name: &str) -> Result<f64, MachineError> {
        let reply: motor::v1::IsPoweredResponse = self
            .call(
                "/viam.component.motor.v1.MotorService/IsPowered",
                motor::v1::IsPoweredRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.power_pct)
    }

    /// Runs a motor at `power`, from -1 to 1, until it is stopped.
    pub async fn set_motor_power(&self, name: &str, power: f64) -> Result<(), MachineError> {
        let _: motor::v1::SetPowerResponse = self
            .call(
                "/viam.component.motor.v1.MotorService/SetPower",
                motor::v1::SetPowerRequest {
                    name: name.to_owned(),
                    power_pct: power,
                    extra: None,
                },
            )
            .await?;
        Ok(())
    }

    /// Whether a board's pin is high.
    pub async fn board_gpio(&self, name: &str, pin: &str) -> Result<bool, MachineError> {
        let reply: board::v1::GetGpioResponse = self
            .call(
                "/viam.component.board.v1.BoardService/GetGPIO",
                board::v1::GetGpioRequest {
                    name: name.to_owned(),
                    pin: pin.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.high)
    }

    /// The share of each cycle a board's pin is high when driven with PWM, from 0 to 1.
    pub async fn board_pwm(&self, name: &str, pin: &str) -> Result<f64, MachineError> {
        let reply: board::v1::PwmResponse = self
            .call(
                "/viam.component.board.v1.BoardService/PWM",
                board::v1::PwmRequest {
                    name: name.to_owned(),
                    pin: pin.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.duty_cycle_pct)
    }

    /// How many times a second a board's pin cycles when driven with PWM.
    pub async fn board_pwm_frequency(&self, name: &str, pin: &str) -> Result<u64, MachineError> {
        let reply: board::v1::PwmFrequencyResponse = self
            .call(
                "/viam.component.board.v1.BoardService/PWMFrequency",
                board::v1::PwmFrequencyRequest {
                    name: name.to_owned(),
                    pin: pin.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.frequency_hz)
    }

    /// Whether a gantry is moving.
    pub async fn gantry_is_moving(&self, name: &str) -> Result<bool, MachineError> {
        let reply: gantry::v1::IsMovingResponse = self
            .call(
                "/viam.component.gantry.v1.GantryService/IsMoving",
                gantry::v1::IsMovingRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(reply.is_moving)
    }

    /// Whether an arm says it is moving.
    pub async fn arm_is_moving(&self, name: &str) -> Result<bool, MachineError> {
        let reply: arm::v1::IsMovingResponse = self
            .call(
                "/viam.component.arm.v1.ArmService/IsMoving",
                arm::v1::IsMovingRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(reply.is_moving)
    }

    /// Whether a motor is running.
    pub async fn motor_is_moving(&self, name: &str) -> Result<bool, MachineError> {
        let reply: motor::v1::IsMovingResponse = self
            .call(
                "/viam.component.motor.v1.MotorService/IsMoving",
                motor::v1::IsMovingRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(reply.is_moving)
    }

    /// A servo's angle from neutral, in degrees.
    pub(crate) async fn servo_position(&self, name: &str) -> Result<f64, MachineError> {
        let reply: servo::v1::GetPositionResponse = self
            .call(
                "/viam.component.servo.v1.ServoService/GetPosition",
                servo::v1::GetPositionRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(f64::from(reply.position_deg))
    }

    /// An encoder's count, and whether it counts ticks or degrees.
    pub(crate) async fn encoder_position(
        &self,
        name: &str,
    ) -> Result<encoder::v1::GetPositionResponse, MachineError> {
        self.call(
            "/viam.component.encoder.v1.EncoderService/GetPosition",
            encoder::v1::GetPositionRequest {
                name: name.to_owned(),
                position_type: None,
                extra: None,
            },
        )
        .await
    }

    /// An arm's joint positions from its base outwards: degrees for joints that turn,
    /// millimetres for joints that slide.
    pub(crate) async fn arm_joints(&self, name: &str) -> Result<Vec<f64>, MachineError> {
        let reply: arm::v1::GetJointPositionsResponse = self
            .call(
                "/viam.component.arm.v1.ArmService/GetJointPositions",
                arm::v1::GetJointPositionsRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.positions.map(|p| p.values).unwrap_or_default())
    }

    /// Where the end of an arm is, in the arm's own frame.
    pub(crate) async fn arm_end_pose(&self, name: &str) -> Result<common::Pose, MachineError> {
        let reply: arm::v1::GetEndPositionResponse = self
            .call(
                "/viam.component.arm.v1.ArmService/GetEndPosition",
                arm::v1::GetEndPositionRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        reply.pose.ok_or_else(|| MachineError::Protocol {
            what: "an arm's end position with no pose".to_owned(),
        })
    }

    /// A gantry's axis positions, in millimetres.
    pub(crate) async fn gantry_positions(&self, name: &str) -> Result<Vec<f64>, MachineError> {
        let reply: gantry::v1::GetPositionResponse = self
            .call(
                "/viam.component.gantry.v1.GantryService/GetPosition",
                gantry::v1::GetPositionRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.positions_mm)
    }

    /// The label of each of a switch's positions, in order; empty when it has none.
    pub(crate) async fn switch_labels(&self, name: &str) -> Result<Vec<String>, MachineError> {
        let reply: switch::v1::GetNumberOfPositionsResponse = self
            .call(
                "/viam.component.switch.v1.SwitchService/GetNumberOfPositions",
                switch::v1::GetNumberOfPositionsRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.labels)
    }

    /// Sets an arm's joints at once, in the arm's own units, and is answered when its
    /// driver says so, which may be before they get there.
    pub(crate) async fn arm_move_to(
        &self,
        name: &str,
        joints: Vec<f64>,
    ) -> Result<(), MachineError> {
        let _: arm::v1::MoveToJointPositionsResponse = self
            .call(
                "/viam.component.arm.v1.ArmService/MoveToJointPositions",
                arm::v1::MoveToJointPositionsRequest {
                    name: name.to_owned(),
                    positions: Some(arm::v1::JointPositions { values: joints }),
                    extra: None,
                },
            )
            .await?;
        Ok(())
    }

    /// Which position a switch is in, counted from 0.
    pub(crate) async fn switch_position(&self, name: &str) -> Result<u32, MachineError> {
        let reply: switch::v1::GetPositionResponse = self
            .call(
                "/viam.component.switch.v1.SwitchService/GetPosition",
                switch::v1::GetPositionRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.position)
    }

    /// The newest picture from each of a camera's sensors, or only from the sensor
    /// called `source` when one is named.
    pub async fn images(
        &self,
        name: &str,
        source: Option<&str>,
    ) -> Result<Vec<Image>, MachineError> {
        Ok(self.images_at(name, source).await?.0)
    }

    /// As [`Client::images`], with when the camera says it took them, in nanoseconds
    /// since 1970 by the machine's clock, when it says.
    pub async fn images_at(
        &self,
        name: &str,
        source: Option<&str>,
    ) -> Result<(Vec<Image>, Option<i64>), MachineError> {
        let reply: camera::v1::GetImagesResponse = self
            .call(
                "/viam.component.camera.v1.CameraService/GetImages",
                camera::v1::GetImagesRequest {
                    name: name.to_owned(),
                    filter_source_names: source.map(str::to_owned).into_iter().collect(),
                    extra: None,
                },
            )
            .await?;
        let captured_ns = reply
            .response_metadata
            .and_then(|meta| meta.captured_at)
            .and_then(|t| {
                t.seconds
                    .checked_mul(1_000_000_000)?
                    .checked_add(i64::from(t.nanos))
            });
        let images = reply
            .images
            .into_iter()
            .map(|image| Image {
                source: image.source_name,
                mime: image.mime_type,
                bytes: image.image,
            })
            .collect();
        Ok((images, captured_ns))
    }

    /// Sends `request`, a JSON object, to the `DoCommand` of the resource `name` of kind
    /// `api` (`rdk:service:motion`), and gives back its JSON reply. For a kind of
    /// viam-server's own; a kind a module defines has a service this app cannot know.
    pub async fn do_command(
        &self,
        api: &str,
        name: &str,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, MachineError> {
        let service =
            crate::command::service_of(api).ok_or_else(|| MachineError::InvalidCommand {
                reason: format!("this app cannot send DoCommand to a {api}"),
            })?;
        crate::command::do_command(self, service, name, crate::command::to_struct(request)?).await
    }

    /// The names of an input controller's buttons and axes, such as `ButtonSouth` and
    /// `AbsoluteX`.
    pub async fn input_controls(&self, name: &str) -> Result<Vec<String>, MachineError> {
        let reply: inputcontroller::v1::GetControlsResponse = self
            .call(
                "/viam.component.inputcontroller.v1.InputControllerService/GetControls",
                inputcontroller::v1::GetControlsRequest {
                    controller: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply.controls)
    }

    /// The newest event of each of an input controller's controls: which control, and
    /// its value, 0 or 1 for a button and -1 to 1 for an axis.
    pub async fn input_events(&self, name: &str) -> Result<Vec<(String, f64)>, MachineError> {
        let reply: inputcontroller::v1::GetEventsResponse = self
            .call(
                "/viam.component.inputcontroller.v1.InputControllerService/GetEvents",
                inputcontroller::v1::GetEventsRequest {
                    controller: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(reply
            .events
            .into_iter()
            .map(|event| (event.control, event.value))
            .collect())
    }

    pub(crate) async fn call<Req, Resp>(
        &self,
        path: &'static str,
        request: Req,
    ) -> Result<Resp, MachineError>
    where
        Req: prost::Message + 'static,
        Resp: prost::Message + Default + 'static,
    {
        self.unary(http::uri::PathAndQuery::from_static(path), request)
            .await
    }

    pub(crate) async fn call_dynamic<Req, Resp>(
        &self,
        path: String,
        request: Req,
    ) -> Result<Resp, MachineError>
    where
        Req: prost::Message + 'static,
        Resp: prost::Message + Default + 'static,
    {
        let path = http::uri::PathAndQuery::try_from(path).map_err(|_| MachineError::Protocol {
            what: "a service name that is not a valid path".to_owned(),
        })?;
        self.unary(path, request).await
    }

    /// Starts a call that streams both ways: `requests` are sent as they come, and the
    /// replies are read from what this gives back. Only starting is limited by the
    /// timeout; the call lasts until either side ends it, and dropping the replies
    /// ends it.
    pub(crate) async fn streaming<Req, Resp>(
        &self,
        path: &'static str,
        requests: impl tonic::codegen::futures_core::Stream<Item = Req> + Send + 'static,
    ) -> Result<tonic::Streaming<Resp>, MachineError>
    where
        Req: prost::Message + Send + Sync + 'static,
        Resp: prost::Message + Default + Send + Sync + 'static,
    {
        let method = path.rsplit('/').next().unwrap_or_default().to_owned();
        let failed = |status: tonic::Status| match status.code() {
            tonic::Code::Unauthenticated => MachineError::NeedsKey {
                address: self.address.clone(),
            },
            _ => MachineError::Call {
                method: method.clone(),
                reason: if status.message().is_empty() {
                    status.code().description().to_owned()
                } else {
                    status.message().to_owned()
                },
            },
        };
        let call = async {
            let mut grpc = tonic::client::Grpc::new(self.channel.clone())
                .max_decoding_message_size(MOST_MESSAGE_BYTES);
            grpc.ready().await.map_err(|error| MachineError::Call {
                method: method.clone(),
                reason: error.to_string(),
            })?;
            grpc.streaming(
                tonic::Request::new(requests),
                http::uri::PathAndQuery::from_static(path),
                tonic::codec::ProstCodec::default(),
            )
            .await
            .map(tonic::Response::into_inner)
            .map_err(failed)
        };
        tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| MachineError::TimedOut {
                what: format!("starting {method} ({} ms)", self.timeout.as_millis()),
            })?
    }

    /// Starts a call that sends `request` and streams its replies back. Only starting
    /// is limited by the timeout: a server sends nothing until its first reply, so a
    /// store that never replies is given up on then. The call lasts until the server
    /// ends it, and dropping the replies ends it.
    pub(crate) async fn server_stream<Req, Resp>(
        &self,
        path: &'static str,
        request: Req,
    ) -> Result<tonic::Streaming<Resp>, MachineError>
    where
        Req: prost::Message + 'static,
        Resp: prost::Message + Default + 'static,
    {
        let method = path.rsplit('/').next().unwrap_or_default().to_owned();
        let call = async {
            let mut grpc = tonic::client::Grpc::new(self.channel.clone())
                .max_decoding_message_size(MOST_MESSAGE_BYTES);
            grpc.ready().await.map_err(|error| MachineError::Call {
                method: method.clone(),
                reason: error.to_string(),
            })?;
            grpc.server_streaming(
                tonic::Request::new(request),
                http::uri::PathAndQuery::from_static(path),
                tonic::codec::ProstCodec::default(),
            )
            .await
            .map(tonic::Response::into_inner)
            .map_err(|status| self.status_error(&method, &status))
        };
        tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| MachineError::TimedOut {
                what: format!("starting {method} ({} ms)", self.timeout.as_millis()),
            })?
    }

    /// How long each call may take.
    pub(crate) fn timeout(&self) -> Duration {
        self.timeout
    }

    /// What a call to `method` that ended with `status` failed with.
    pub(crate) fn status_error(&self, method: &str, status: &tonic::Status) -> MachineError {
        match status.code() {
            tonic::Code::Unauthenticated => MachineError::NeedsKey {
                address: self.address.clone(),
            },
            _ => MachineError::Call {
                method: method.to_owned(),
                reason: if status.message().is_empty() {
                    status.code().description().to_owned()
                } else {
                    status.message().to_owned()
                },
            },
        }
    }

    async fn unary<Req, Resp>(
        &self,
        path: http::uri::PathAndQuery,
        request: Req,
    ) -> Result<Resp, MachineError>
    where
        Req: prost::Message + 'static,
        Resp: prost::Message + Default + 'static,
    {
        let method = path
            .path()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let mut request = tonic::Request::new(request);
        if let Some(id) = &self.session {
            request.metadata_mut().insert(SESSION_KEY, id.clone());
        }
        let call = async {
            let mut grpc = tonic::client::Grpc::new(self.channel.clone())
                .max_decoding_message_size(MOST_MESSAGE_BYTES);
            grpc.ready().await.map_err(|error| MachineError::Call {
                method: method.clone(),
                reason: error.to_string(),
            })?;
            grpc.unary(request, path, tonic::codec::ProstCodec::default())
                .await
                .map(tonic::Response::into_inner)
                .map_err(|status| match status.code() {
                    tonic::Code::Unauthenticated => MachineError::NeedsKey {
                        address: self.address.clone(),
                    },
                    _ => MachineError::Call {
                        method: method.clone(),
                        reason: if status.message().is_empty() {
                            status.code().description().to_owned()
                        } else {
                            status.message().to_owned()
                        },
                    },
                })
        };
        tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| MachineError::TimedOut {
                what: format!("waiting for {method} ({} ms)", self.timeout.as_millis()),
            })?
    }
}

/// Why a dial failed, in the terms a person can act on. The connection library only
/// gives text, so a refused key is recognised by the status it reports.
fn dial_error(address: &str, reason: &str, with_key: bool) -> MachineError {
    if with_key && reason.contains("Unauthenticated") {
        MachineError::KeyRefused {
            address: address.to_owned(),
        }
    } else {
        MachineError::Unreachable {
            address: address.to_owned(),
            reason: reason.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dial_error_should_say_a_key_was_refused() {
        let reason =
            r#"without_mdns err: Some(status: Unauthenticated, message: "invalid credentials")"#;

        assert_eq!(
            dial_error("bench:8080", reason, true),
            MachineError::KeyRefused {
                address: "bench:8080".to_owned()
            }
        );
    }

    #[test]
    fn dial_error_should_say_unreachable_for_anything_else() {
        assert!(matches!(
            dial_error("bench:8080", "connection refused", true),
            MachineError::Unreachable { .. }
        ));
    }

    #[test]
    fn api_key_should_never_print_its_secret() {
        let key = ApiKey {
            id: "key-id".to_owned(),
            key: "s3cret".to_owned(),
        };

        assert!(!format!("{key:?}").contains("s3cret"));
    }
}

/// `viam.service.slam.v1.GetPositionRequest`, the one part of the SLAM service's API
/// this crate speaks, written out here instead of vendoring its definitions.
#[derive(Clone, PartialEq, prost::Message)]
struct SlamPositionRequest {
    #[prost(string, tag = "1")]
    name: String,
}

/// `viam.service.slam.v1.GetPositionResponse`.
#[derive(Clone, PartialEq, prost::Message)]
struct SlamPositionResponse {
    #[prost(message, optional, tag = "1")]
    pose: Option<common::Pose>,
}
