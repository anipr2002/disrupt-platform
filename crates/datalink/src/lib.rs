//! The data link: serves engine queries to a renderer over a local WebSocket.
//!
//! Sample data deliberately does not travel over Tauri's IPC. Measurements showed that
//! bursts of Tauri channel messages freeze the UI thread while a loopback WebSocket
//! does not (see `docs/learnings.md`). Using a WebSocket also means the same UI code
//! runs inside the desktop app and in a plain browser during development and testing.
//!
//! # Protocol
//!
//! The client connects to `ws://127.0.0.1:<port>/?token=<token>`. A wrong or missing
//! token is refused with HTTP 401 before the WebSocket is established.
//!
//! The client drives everything by sending JSON text messages; the server never sends
//! unprompted. A renderer therefore asks for exactly one frame per screen refresh and
//! can never fall behind a queue.
//!
//! | Client sends | Server replies |
//! |---|---|
//! | `{"type":"catalog"}` | text: `{"type":"catalog","signals":[{"id","name","unit","source"}],"latest_ns":"…"}` |
//! | `{"type":"frame","id":1,"signals":[0,1],"span_ns":10000000000,"buckets":1200}` | binary frame, layout in [`disrupt_engine::wire`] |
//! | `{"type":"read","id":2,"signals":[0],"t0_ns":"…","t1_ns":"…"}` | text: `{"type":"reading","id":2,"readings":[{"signal","at_start","at_end","summary"}]}` |
//! | `{"type":"profile","id":3,"t0_ns":"…","t1_ns":"…"}` | text: `{"type":"profile","id":3,"root":{"name":"all","self":0,"children":[…]}}` |
//! | `{"type":"connect","id":4,"address":"192.168.1.42:8080","key_id":"…","key":"…"}` | text: a `machine` reply, at once. The key is optional |
//! | `{"type":"disconnect","id":5}` | text: a `machine` reply |
//! | `{"type":"machine","id":6}` | text: `{"type":"machine","id":6,"state","address","problem","session","key_id","key_problem","resources":[{"api","name","plotted","problem","model"}],"run","access","health"}`. `model` is null unless the configuration can be read; an arm also has `pacing` (`driver`, `paced`, `simulated` or `unknown`) and, when its driver refuses every move, `"read_only":true` |
//! | `{"type":"stop","id":7}` | text: `{"type":"stopped","id":7,"teleop":[{"service","problem"}…]}` once everything that can move was told to stop and every motion service to end its teleop; `problem` says why one did not, or is null |
//! | `{"type":"control","id":8,"component":"motor1","command":{"do":"motor_power","power":0.3}}` | text: `{"type":"controlled","id":8,"holding":null}` once the component has done it. A command known to drop a robot is not sent unless the request has `"confirmed":true`: the error reply then has `confirm`, what it does in words, to put to the person |
//! | `{"type":"run","id":9,"config":"~/robot/machine.json"}` | text: a `machine` reply, once viam-server has been started from that file |
//! | `{"type":"logs","id":10,"t0_ns":"…","t1_ns":"…","limit":500,"min_level":"warn","text":"motor"}` | text: `{"type":"logs","id":10,"entries":[{"t_ns","level","logger","caller","message","fields"}],"total":n}`. `min_level` and `text` are optional; `total` counts only the entries they let through |
//! | `{"type":"health_changes","id":34,"t0_ns":"…","t1_ns":"…","limit":500}` | text: `{"type":"health_changes","id":34,"changes":[{"t_ns","api","name","change","error"}],"total":n}` |
//! | `{"type":"probe","id":28,"addresses":["192.168.1.42:8080"]}` | text: `{"type":"probed","id":28,"up":[true]}`, whether anything answers at each address, without connecting to it; at most 64 |
//! | `{"type":"config","id":11}` | text: `{"type":"config","id":11,"path":"…","text":"…"}` |
//! | `{"type":"save_config","id":12,"text":"{…}"}` | text: `{"type":"config_saved","id":12}` once the file is written |
//! | `{"type":"change_config","id":73,"changes":[{"kind":"frame","component":"arm1","frame":{…}}],"base":"{…}","save":true}` | text: `{"type":"config_changed","id":73,"before":"{…}","after":"{…}","saved":true}`. Each change is `frame` (`component`, `frame` or null), `attributes` (`component`, `set`: each one given, null taking it away), `add` (`component`: a whole entry) or `remove` (`component`); everything else is kept as written. `base` and `save` are optional |
//! | `{"type":"config_versions","id":32}` | text: `{"type":"config_versions","id":32,"kept":true,"versions":[{"t_ns":"…","source","bytes"}]}`, newest first |
//! | `{"type":"config_version","id":33,"t_ns":"…"}` | text: `{"type":"config_version","id":33,"t_ns":"…","text":"{…}"}` |
//! | `{"type":"machines","id":29}` | text: `{"type":"machines","id":29,"folder","machines":[{"name","config","address","components","problem"}]}`, by name |
//! | `{"type":"new_machine","id":30,"name":"bench arm","parts":"simulated"}` | text: `{"type":"made","id":30,"machine":{…}}`, as listed, once its configuration is written. `parts` is `simulated` or `none` |
//! | `{"type":"delete_machine","id":31,"name":"bench arm"}` | text: a `machines` reply, once its file is deleted |
//! | `{"type":"dashboards","id":90,"machine":"localhost:8080","since":7}` | text: `{"type":"dashboards","id":90,"kept":true,"revision":8,"shown":"d1","dashboards":[dashboard…]}`, the dashboards arranged for the machine at that address, in the order they were made, and the id of the one shown; `dashboards` and `shown` are null when nothing changed since revision `since`, which is optional. `kept` is false, with none, when this app keeps no dashboards |
//! | `{"type":"save_dashboard","id":91,"machine":"…","dashboard":{…},"show":true}` | text: a `dashboards` reply, once the dashboard is written, in place of the one with its id or after the others; refused, saying why, when it is not one the app can show. With `show`, or when none was shown, it becomes the one shown. `show` is optional |
//! | `{"type":"delete_dashboard","id":92,"machine":"…","dashboard":"d1"}` | text: a `dashboards` reply; the first left is shown when the one shown goes |
//! | `{"type":"show_dashboard","id":93,"machine":"…","dashboard":"d2"}` | text: a `dashboards` reply with that one shown |
//! | `{"type":"import_layout","id":94,"machine":"…","dashboard":"d3","name":"Bench","text":"{…}","show":true}` | text: `{"type":"imported","id":94,"kept","revision","shown","dashboards":[…],"unshown":["…"]}`, once the Foxglove layout `text` is kept as the dashboard `d3`, its text beside it; `unshown` says in words what of the layout it does not show. Refused, saying why, when `text` is not a layout. `show` is optional |
//! | `{"type":"export_layout","id":95,"machine":"…","dashboard":{…}}` | text: `{"type":"layout","id":95,"text":"{…}"}`, the dashboard as a Foxglove layout: written into the layout it was imported from, byte for byte where nothing changed, else into one of its own |
//! | `{"type":"do_command","id":17,"component":"gen1","command":{…}}` | text: `{"type":"command_result","id":17,"result":{…}}`, the component's answer. `confirmed` as for `control` |
//! | `{"type":"image","id":18,"component":"cam1","source":"color"}` | binary picture, layout below. `source` is optional |
//! | `{"type":"image","id":49,"component":"cam1","at_ns":"…"}` | binary picture: the newest one taken by then that is still kept |
//! | `{"type":"cameras","id":50}` | text: `{"type":"cameras","id":50,"cameras":["cam1"]}`, the cameras this connection can show pictures of, by name |
//! | `{"type":"frames","id":54}` | text: `{"type":"frames","id":54,"revision":3,"system":{"frames":[…]}}`, the machine's frame system, to draw its scene; see `scene.rs` |
//! | `{"type":"path","id":80,"signals":[3,4,5],"t0_ns":"…","t1_ns":"…","points":600}` | text: `{"type":"path","id":80,"points":[{"t_ns":"…","values":[x,y,theta]}]}`, where the signals went together, thinned to about `points` moments, for a rover's path; see `scene.rs` |
//! | `{"type":"place_base","id":81,"base":"rover","source":"odometry"}` | text: `{"type":"placed_base","id":81}`; what places a base in the scene, `"source":null` for nothing or `"automatic":true` for the app's choice; see `scene.rs` |
//! | `{"type":"obstacles","id":55,"since":41,"at_ns":"…"}` | text: `{"type":"obstacles","id":55,"revision":42,"obstacles":[…],"stores":[…]}`, what the machine's world state stores hold as followed, and how each is followed; `obstacles` null when unchanged since `since`; for a recording, as of `at_ns`; see `scene.rs` |
//! | `{"type":"plan","id":66,"component":"arm1","goal":{"frame":"world","pose":{…}}}` | text: `{"type":"plan","id":66,"plan":{…}}`, how the motion service would move the arm's end there, moving nothing; see `motion.rs` |
//! | `{"type":"planned","id":67,"plan":3}` | text: a `plan` reply with plan 3 as it was kept, or as a recording played back holds it |
//! | `{"type":"recorded_plans","id":69}` | text: `{"type":"recorded_plans","id":69,"plans":[{"plan","recorded_ns","runs"}]}`, the plans a recording played back holds, each with what became of its runs and who asked; none live; see `motion.rs` |
//! | `{"type":"run_plan","id":68,"plan":3}` | text: `{"type":"plan_ran","id":68}`, once the arm has gone through exactly the steps of plan 3, no faster than the machine's speed limit (`speed_deg_s`, if given, runs it slower); refused if an arm has moved since |
//! | `{"type":"move_limit","id":69}` | text: `{"type":"move_limit","id":69,"speed_deg_s":10,"accel_deg_s2":20}`, the speed limit every run of a plan on the machine connected is sent with |
//! | `{"type":"set_move_limit","id":70,"speed_deg_s":20}` | text: a `move_limit` reply with the limit set, from 0.1 to 180 °/s, for that machine while the app runs |
//! | `{"type":"cloud","id":63,"component":"cam1","points":200000}` | binary point cloud, layout below: a new one from the camera, at most `points` of it |
//! | `{"type":"cloud","id":64,"component":"cam1","points":200000,"at_ns":"…"}` | binary point cloud: the newest one taken by then that is still kept |
//! | `{"type":"clouds","id":65}` | text: `{"type":"clouds","id":65,"cameras":["cam1"]}`, the cameras this connection can show point clouds of, by name |
//! | `{"type":"drawings","id":66,"since":41}` | text: `{"type":"drawings","id":66,"revision":42,"listening":{"state":"on","port":3030},"count":3,"entities":[…]}`, what programs drew with Viam's visualizer client; `entities` is null when nothing changed since `since`, which is optional; `"at_ns":"…"` asks a recording for what was drawn then, with `cleared_ns` when everything was last cleared by then; see `drawn.rs` |
//! | `{"type":"drawn_points","id":67,"uuid":"…","points":200000}` | binary point cloud: the points of the thing drawn with that id, thinned like a camera's; `"at_ns":"…"` asks a recording for those it had then |
//! | `{"type":"clear_drawings","id":68}` | text: `{"type":"drawings_cleared","id":68,"removed":3}`, once everything drawn is taken away |
//! | `{"type":"segmenters","id":70}` | text: `{"type":"segmenters","id":70,"cameras":[{"camera":"cam1","services":["segmenter"]}]}`, each camera whose view a vision service segments in 3D, with those services; in a recording, each camera it holds segments of, with none |
//! | `{"type":"segments","id":71,"camera":"cam1","service":"segmenter","points":200000}` | binary segments, laid out as `segments.rs` says: the objects the service finds in the camera's view now, at most `points` of their points in all, asked at most ten times a second a camera |
//! | `{"type":"segments","id":72,"camera":"cam1","points":200000,"at_ns":"…"}` | binary segments: the newest found by then that are still kept, or that a recording holds |
//! | `{"type":"vision","id":54,"camera":"cam1"}` | text: `{"type":"vision","id":54,"services":[{"name","detections","classifications","segments"}]}`, the vision services whose own camera this is, by name; none in a recording |
//! | `{"type":"image","id":55,"component":"cam1","vision":"finder"}` | binary picture taken by that vision service, with what it found in the header's `vision` |
//! | `{"type":"on_screen","id":69,"cameras":["cam1"]}` | text: `{"type":"on_screen","id":69}`; every camera this connection has on screen now, by name, replacing what it said before, so over a network they are taken while it shows them (see below) |
//! | `{"type":"recording","id":19}` | text: `{"type":"recording","id":19,"folder","auto","named","problem","episode"}`; `auto` and `named` are `{"file","name","machine","started_ns"}` or null |
//! | `{"type":"recordings","id":20}` | text: `{"type":"recordings","id":20,"files":[{"file","name","kept","machine","t0_ns","t1_ns","bytes","writing","problem","episodes"}]}`, newest first |
//! | `{"type":"record","id":21,"name":"arm test"}` | text: a `recording` reply, once the file is started |
//! | `{"type":"end_recording","id":22}` | text: a `recording` reply, once the file is finished |
//! | `{"type":"keep","id":23,"file":"auto/…"}` | text: `{"type":"kept","id":23,"file":"kept/…"}`, its new name |
//! | `{"type":"find","id":47,"signal":"motor1/current","side":"above","value":2,"limit":20}` | text: `{"type":"found","id":47,"recordings":[{"file":"auto/….mcap","unit":"A","stretches":[{"t0_ns":"…","t1_ns":"…","extreme":2.41}],"more":0}],"searched":3,"writing":1,"unread":0}`: the stretches during which the signal was above (or `"below"`) the value, in every finished recording, newest recording first and oldest stretch first, at most `limit` of each (20 unless told, 200 at most) with `more` counting the rest. A stretch runs from the first sample on that side to the first one back, or a gap; `extreme` is the sample furthest on that side. `searched` recordings hold the signal; `writing` are being written and are searched once they end; `unread` could not be searched, being unfinished or unreadable |
//! | `{"type":"recorded_signals","id":48}` | text: `{"type":"recorded_signals","id":48,"signals":[{"name":"motor1/current","unit":"A"}]}`: the signals the finished recordings hold, by name |
//! | `{"type":"alerts","id":51}` | text: `{"type":"alerts","id":51,"alerts":[{"alert":1,"signal":"motor1/current","side":"above","value":2,"since_ns":null}]}`: the alerts set on the machine shown, oldest first; `since_ns` is when the signal went past the value, if it is there now |
//! | `{"type":"set_alert","id":52,"signal":"motor1/current","side":"above","value":2}` | text: `{"type":"alert","id":52,"alert":{…}}`: the signal of the machine connected is watched from now on, and an episode is marked by `alert` each time it goes past the value and has come back for a second. The same alert set twice is one alert |
//! | `{"type":"delete_alert","id":53,"alert":1}` | text: `{"type":"alert_deleted","id":53}` |
//! | `{"type":"episodes","id":40,"t0_ns":"…","t1_ns":"…"}` | text: `{"type":"episodes","id":40,"episodes":[episode…],"open"}`, those of the machine shown with any part in the stretch, oldest first |
//! | `{"type":"mark_episode","id":41,"name":"stall","t0_ns":"…","t1_ns":"…"}` | text: `{"type":"episode","id":41,"episode":{…}}`, once it is written down. `name` is optional |
//! | `{"type":"begin_episode","id":42,"name":"grasp"}` | text: a `recording` reply, whose `episode` is the one begun. `name` is optional |
//! | `{"type":"end_episode","id":43}` | text: an `episode` reply, the one begun, from then to now |
//! | `{"type":"rename_episode","id":44,"episode":3,"name":"overshoot"}` | text: an `episode` reply |
//! | `{"type":"note_episode","id":46,"episode":3,"note":"kd 0.05"}` | text: an `episode` reply. An empty `note` takes it away |
//! | `{"type":"delete_episode","id":45,"episode":3}` | text: `{"type":"episode_deleted","id":45}` |
//! | `{"type":"gains","id":24,"motor":"motor1"}` | text: `{"type":"gains","id":24,"motor":"motor1","gains":{"p","i","d"}}`; `gains` is null for a motor with no control loop |
//! | `{"type":"set_gains","id":25,"motor":"motor1","p":0.1,"i":0.5,"d":0}` | text: a `gains` reply, once viam-server has rebuilt the motor with them |
//! | `{"type":"step","id":26,"motor":"motor1","rpm":60,"seconds":2}` | text: `{"type":"step","id":26,"from_ns","held_ms","target","speeds":[[ms,rpm]…],"rise_ms","overshoot","settling_ms","steady_error","sampled"}` |
//! | `{"type":"auto_tune","id":27,"motor":"motor1"}` | text: a `gains` reply with the gains viam-server found, once they are in the configuration |
//! | `{"type":"agents","id":13}` | text: `{"type":"agents","id":13,"connected":n,"policy":{"read","move"},"asking":[call…],"held_since_ns","command","problem"}` |
//! | `{"type":"rule","id":14,"group":"move","rule":"allow"}` | text: an `agents` reply. Groups `read`, `move`; rules `allow`, `ask`, `refuse` |
//! | `{"type":"decide","id":15,"call":3,"allow":true}` | text: `{"type":"decided","id":15,"found":true}`; `found` is false when nothing was waiting |
//! | `{"type":"allow_agents","id":70}` | text: an `agents` reply, once agents may move again within the rules |
//! | `{"type":"usage_limits","id":71}` | text: `{"type":"usage_limits","id":71,"agents":[{"agent","plan","windows":[{"label","used_percent","resets_ms","length_ms"}…],"problem","checked_ms"}…]}`: how much of their plans Claude Code and Codex have left, asked of each one's own program with its own sign-in (`disrupt_usage_limits`) and kept for 30 s. `problem` says why an agent has no windows |
//! | `{"type":"calls","id":16,"t0_ns":"…","t1_ns":"…","limit":500}` | text: `{"type":"calls","id":16,"calls":[call…],"total":n}` |
//! | `{"type":"shell_open","id":35,"service":"shell","cols":80,"rows":24}` | text: `{"type":"shell_opened","id":35,"shell":1}`, once viam-server has started it |
//! | `{"type":"shell_write","id":36,"shell":1,"data":"ls\r"}` | text: `{"type":"shell_written","id":36}` |
//! | `{"type":"shell_resize","id":37,"shell":1,"cols":120,"rows":40}` | text: `{"type":"shell_resized","id":37}` |
//! | `{"type":"shell_read","id":38,"shell":1}` | text: `{"type":"shell_output","id":38,"data":"…","ended":null}`, once the shell has written something |
//! | `{"type":"shell_close","id":39,"shell":1}` | text: `{"type":"shell_closed","id":39}` |
//! | `{"type":"assistant_models","id":39,"agent":"claude"}` | text: `{"type":"assistant_models","id":39,"agent":"claude","models":[{"id":"sonnet","name":"Sonnet 5.5","description":"…","default":false}…]}`, as the agent's own program lists them |
//! | `{"type":"assistant_start","id":40,"agent":"claude","model":"sonnet"}` | text: `{"type":"assistant_started","id":40,"conversation":1}` once the person's own `claude` or `codex` has been started, on `model` or its own default when left out; see "The assistant" below |
//! | `{"type":"assistant_model","id":45,"conversation":1,"model":"haiku"}` | text: `{"type":"assistant_model_set","id":45}`; answers from then on use `model` |
//! | `{"type":"assistant_say","id":41,"conversation":1,"text":"What is moving?"}` | text: `{"type":"assistant_said","id":41}`; an `error` while it is still answering |
//! | `{"type":"assistant_read","id":42,"conversation":1,"after":0}` | text: `{"type":"assistant_events","id":42,"events":[{"kind",…}…],"next":n}`, once there is an event after `after` |
//! | `{"type":"assistant_stop","id":43,"conversation":1}` | text: `{"type":"assistant_stopped","id":43}`; the answer under way ends with a `done` event, `stopped` |
//! | `{"type":"assistant_close","id":44,"conversation":1}` | text: `{"type":"assistant_closed","id":44}` |
//! | `{"type":"board","id":71,"camera":"cam1","board":{"columns":9,"rows":6,"square_mm":25}}` | text: `{"type":"board","id":71,"t_ns":"…","width_px","height_px","corners":[[u,v]…],"found_ms"}`, a checkerboard's corners in the camera's newest picture, or null; see `calibration.rs` |
//! | `{"type":"calibrate","id":72,"board":{…},"width_px":640,"height_px":480,"pictures":[[[u,v]…]…]}` | text: `{"type":"calibration","id":72,"intrinsics","distortion","spread","error_px","pictures","solve_ms"}`, the camera's lens from those corners; see `calibration.rs` |
//! | `{"type":"place_camera","id":73,"board":{…},"intrinsics":{…},"distortion":{…},"sightings":[…]}` | text: `{"type":"camera_placed","id":73,"camera_in_parent","error_px","pictures","solve_ms"}`, where the camera is from pictures of the board at a known place; see `calibration.rs` |
//! | `{"type":"camera_lens","id":74,"camera":"cam1"}` | text: `{"type":"camera_lens","id":74,"intrinsics","distortion","distortion_model"}`, what the camera says of its lens |
//! | `{"type":"source_open","id":94,"kind":"foxglove","url":"ws://localhost:8765"}` | text: a `source` reply, at once, with the connection still being made. `kind` is `foxglove` or `rosbridge` with `url` (`ws://` and port 8765 or 9090 added when left out), or `files` with `"paths":["/data/run.mcap","https://…/run.bag"]`, answered once their indexes are read; with `"compare":[{"paths":["/data/run2.mcap"],"offset_ns":"1500000000"}]` each recording given is compared with them as Foxglove's comparison mode does, in a slot of its own, placed to start with the first and slid by `offset_ns` (opened again with another offset to slide it). Any other source is let go of first; see "The source" below |
//! | `{"type":"source_close","id":95}` | text: a `source` reply, `idle` |
//! | `{"type":"source","id":96}` | text: `{"type":"source","id":96,"kind","state","name","url","paths","problem","server":{"name","protocol","ros_distro","ros","capabilities"},"since_ns":"…","topics":n,"problems":n,"epoch":n,"playback":{"start_ns","end_ns","at_ns","playing","speed","looping","range_ns"},"compared":[{"slot","prefix","paths","offset_ns","shift_ns","start_ns","end_ns"}],"attempts":n,"retry_ns":"…"}`; `playback` only for files; `compared` the recordings compared with them, each in its slot (`B`, …), its topics behind `prefix` (`//B`), its own times moved by `shift_ns`, slid `offset_ns` from starting with the first; `attempts` (failed since opened or lost) and `retry_ns` (when the next attempt starts, null while one is made) for a live source not connected |
//! | `{"type":"source_topics","id":97}` | text: `{"type":"source_topics","id":97,"topics":[{"topic","schema","encoding","schema_encoding","problem","subscribed","rate_hz","messages"}]}`, by name |
//! | `{"type":"source_problems","id":98}` | text: `{"type":"source_problems","id":98,"problems":[{"level","kind","topic","message","count","from_ns","until_ns","action","checked_ns"}]}` |
//! | `{"type":"source_want","id":99,"panel":"plot-1","topics":["/odom"]}` | text: `{"type":"source_wanted","id":99}`: the topics that panel needs now, replacing what it said before; none forgets the panel |
//! | `{"type":"source_ask","id":100,"panel":"raw-1","processor":"raw_messages","body":{"topic":"/scan"}}` | text: `{"type":"source_answer","id":100,"epoch":n,"body":{…}}`, the processor's answer, or binary, laid out as `source.rs` says, for bulk data. Each processor documents its own `body` (`disrupt_live::processor`) |
//! | `{"type":"playback","id":101,"playing":true,"seek_ns":"…","speed":2,"looping":false,"range_ns":["…","…"]}` | text: `{"type":"playback","id":101,"playback":{…},"epoch":n}`; every field optional; `range_ns` holds playback to a stretch, `null` lets it go; files only |
//! | `{"type":"source_publish","id":102,"topic":"/cmd_vel","schema":"geometry_msgs/msg/Twist","message":{"linear":{"x":0.5}}}` | text: `{"type":"source_published","id":102,"topic","schema","encoding"}` once sent; advertised first if it is not yet. `schema` is optional for a topic offered or advertised already |
//! | `{"type":"source_advertise","id":103,"topic":"/cmd_vel","schema":"geometry_msgs/msg/Twist"}` | text: a `source_published` reply |
//! | `{"type":"source_unadvertise","id":104,"topic":"/cmd_vel"}` | text: `{"type":"source_unadvertised","id":104}` |
//! | `{"type":"source_services","id":105}` | text: `{"type":"source_services","id":105,"services":[{"name","type"}]}` |
//! | `{"type":"source_call","id":106,"service":"/set_flag","request":{"data":true}}` | text: `{"type":"source_called","id":106,"response":{…}}`, the service's answer as JSON |
//! | `{"type":"source_parameters","id":107,"names":["/node.speed"]}` | text: `{"type":"source_parameters","id":107,"parameters":[{"name","value"}]}`; no names for every parameter |
//! | `{"type":"source_set_parameters","id":108,"parameters":[{"name":"/node.speed","value":2.5}]}` | text: a `source_parameters` reply with them as the source then has them |
//! | `{"type":"source_check_bridge","id":110}` | text: a `source_problems` reply once the ROS 2 foxglove_bridge connected to has said again how many messages it keeps per topic, which is remembered in place of what it said before; an `error` saying why when it cannot be asked. While it answers, the bridge sends nothing to anyone for about a second |
//! | `{"type":"source_scripts","id":111,"outputs":[{"topic":"/studio_script/doubled","schema_name":"doubled","schema":"{…}"}]}` | text: `{"type":"source_scripts","id":111,"taken":[null]}`: the output topics this renderer's user scripts write from now on, replacing what it said before, each with the name and JSON Schema its TypeScript gives; `taken` says, for each in turn, null or why it was refused (a topic the source offers itself, or another renderer's script writes). See `disrupt_live::scripts` |
//! | `{"type":"source_script_messages","id":112,"epoch":3,"messages":[{"topic":"/studio_script/doubled","log_time_ns":"…","message":{…}}]}` | text: `{"type":"source_script_messages","id":112,"handed":1}`: what this renderer's scripts returned, each with the log time of the message it answered, handed to every processor as messages of the output topic, unless the processors started over since `epoch` (the epoch of the `user_scripts` take that brought the inputs) |
//! | `{"type":"source_events","id":113}` | text: `{"type":"source_events","id":113,"kept":true,"events":[{"id","start_ns","end_ns","metadata":{…},"from"}]}`, the events of the recordings open, by when they start: those they carry in MCAP metadata records (`from` `"recording"`, see `disrupt_live::events`), those made here (`"kept"`), and the episodes marked on the machine an app's own recording was of (`"episode"`). `kept` is false when this app keeps none. Files only |
//! | `{"type":"source_event_save","id":114,"event":"kept:2","start_ns":"…","end_ns":"…","metadata":{"name":"slip"}}` | text: `{"type":"source_event","id":114,"event":{…}}`, once it is written beside the recording: a new event when `event` is left out, otherwise that one changed. Only events made here can be changed |
//! | `{"type":"source_event_delete","id":115,"event":"kept:2"}` | text: `{"type":"source_event_deleted","id":115}` |
//! | `{"type":"event_types","id":116}` | text: `{"type":"event_types","id":116,"types":[{"name","color","properties":[{"key","kind","required","options"}]}]}`, the event types kept on this computer (`disrupt_live::event_types`) in the order made: `color` a slot of the app's eight series colours, `kind` one of `text`, `multiline_text`, `boolean`, `number`, `select`, `multi_select`. An event is of a type when its `type` property names it, and saving one checks it against its type |
//! | `{"type":"event_type_save","id":117,"was":"slip","event_type":{…}}` | text: `{"type":"event_types",…}` with every type, once kept: a new type when `was` is left out, otherwise that one changed; a type renamed takes the events made here with it |
//! | `{"type":"event_type_delete","id":118,"name":"slip"}` | text: `{"type":"event_types",…}` with the types left; its events keep their properties |
//! | `{"type":"source_export","id":119,"path":"/data/run-range.mcap","range_ns":["…","…"],"topics":["/imu"],"replace":false}` | text: a `source_export` reply at once, `writing`: the messages of the recording open (not of one compared with it) logged within `range_ns` are written to a new MCAP file at `path` on a thread of its own, with every topic when `topics` is left out or null; see `disrupt_live::export`. Refused while another is being written. `replace` lets it write over a file already there, never over the recording itself |
//! | `{"type":"source_export_state","id":120}` | text: `{"type":"source_export","id":120,"export":{"state","path",…}}`: `state` is `idle`, `writing` (with `done` from 0 to 1, `messages`, `bytes`), `done` (also `file_bytes`, `topics`, `latched`, `events`, `took_ms`), `failed` (with `problem`) or `cancelled` |
//! | `{"type":"source_export_cancel","id":121}` | text: a `source_export` reply, `cancelled`, once writing has stopped and nothing is left at its destination |
//! | `{"type":"source_launch","id":116}`, or with `"look":true` to ask Docker's contexts again and answer once they have | text: `{"type":"source_launch","id":116,"state","kind","way","way_id","url","problem","log":["…"],"looking","offers":[{"kind","way","cannot","groups":[{"id","title","detail","problem","ways":[{"id","title","detail","cannot","install","caveat","distros":["jazzy"],"built":["jazzy"]}]}]}]}`: the ROS bridge started from here (`state` is `idle`, `building`, `starting`, `running` or `failed`), and for `foxglove` and `rosbridge` every way one could be started, grouped as this computer's ROS installs and each Docker context (a container running ROS to start beside, a new container of a distribution in `distros`; a remote `ssh://` context the same, tunnelled), each with why it cannot (`cannot`) and what would let it (`install`); `way` and `cannot` say what a press naming no way does; see `disrupt_live::launch` |
//! | `{"type":"source_launch_start","id":117,"kind":"foxglove","way":"docker:orbstack:new","distro":"humble"}` (`way` and `distro` optional) | text: a `source_launch` reply at once, `starting` or `building`; any bridge started here before is stopped first. Once it says it listens (and a remote one is tunnelled here), the source is connected to it as `source_open` would. An `error` says why it cannot be started that way at all |
//! | `{"type":"source_launch_stop","id":118}` | text: a `source_launch` reply, `idle`, once the bridge started here is told to stop |
//! | `{"type":"source_stop","id":109}` | text: `{"type":"source_stopped","id":109,"zeroed":["/cmd_vel"],"unadvertised":["/cmd_vel"],"failed":[{"topic","why"}],"cannot":"…"}`, at once |
//! | `{"type":"video_export","id":122,"path":"/clips/slip.mp4","format":"mp4","width":1280,"height":720,"fps":30,"frames":300,"replace":false,"palette":"per_frame","dither":true}` | text: a `video_export` reply at once, `preparing` (with `fetching` true while Cisco's H.264 library is fetched, the first time), or an `error` saying why it cannot start; see "Video export" below |
//! | `{"type":"video_export_step","id":123,"at_ns":"…"}` | text: `{"type":"video_export_stepped","id":123,"playback":{…},"epoch":n}` once playback of the files open is paused at `at_ns` and every panel's processor has taken each wanted message logged up to then |
//! | binary: a frame, laid out as `video_export.rs` says | text: `{"type":"video_export_frame","id":…,"export":{…}}` once encoded |
//! | `{"type":"video_export_finish","id":124}` | text: a `video_export` reply once every frame sent is encoded and the file is whole at `path`: `done` (with `frames`, `file_bytes`, `took_ms`) or `failed` |
//! | `{"type":"video_export_state","id":125}` | text: `{"type":"video_export","id":125,"export":{"state","path",…}}`: `state` is `idle`, `preparing`, `writing` (with `frames` encoded of `total`), `done`, `failed` (with `problem`) or `cancelled` |
//! | `{"type":"video_export_cancel","id":126}` | text: a `video_export` reply, `cancelled`, once nothing is left at its destination |
//! | `{"type":"platform_recordings","id":113,"server":"http://127.0.0.1:4890","device_id":"dev_…","start":"…","end":"…"}` | text: `{"type":"platform_recordings","id":113,"server","recordings":[…],"devices":[…],"most":2000}`: a data platform server's recordings, newest first, at most `most`, and its devices, as its API gives them (`disrupt_platform_api`); `device_id`, `start` and `end` (RFC 3339) are optional. The engine reaches the server, not the window |
//! | `{"type":"platform_link","id":114,"server":"…","recording":"rec_…"}` | text: `{"type":"platform_link","id":114,"link":"http://…"}`, where the recording is read from by range, to open as `files` |
//! | `{"type":"platform_account","id":122,"server":"…"}` | text: `{"type":"platform_account","id":122,"server","standing":{"state",…}}`: where the app stands with the server: `open` (it has no sign-in), `signed_out` (with `problem`, why, when something ended or refused it), `waiting` (with `code`, `page` to type it on, `expires_in` seconds), or `signed_in` (with `role`, `email`, `name`, `problem`). The engine keeps the session in the system's keychain; the window never sees it or a token |
//! | `{"type":"platform_sign_in","id":123,"server":"…"}` | text: a `platform_account` reply, `waiting`, with a code to type on the server's sign-in page; the engine signs in once someone types it, which `platform_account` then says |
//! | `{"type":"platform_sign_out","id":124,"server":"…"}` | text: a `platform_account` reply, `signed_out`, once the session is ended at the sign-in and forgotten here |
//! | `{"type":"platform_open_page","id":125,"server":"…"}` | text: a `platform_account` reply, after the page the waiting code is typed on opens in the system's browser; nothing opens when no code waits |
//! | anything invalid | text: `{"type":"error","id":1,"message":"…"}` |
//!
//! Agent access is how the operator sees and governs AI agents (see `disrupt_agent`).
//! A call is `{"call","agent","tool","words","arguments","group","t_start_ns","t_end_ns",
//! "state","decided_by","outcome","kind"}`: `state` is `asking`, `running`, `done`, `failed` or
//! `refused`, and `decided_by` is `rule`, `operator`, `timeout`, `stop` or `agent`.
//! `kind` is `agent` for an agent's call, or `hold` or `allow` for the operator holding
//! agents' moves with Stop and allowing them again, which are listed among the calls so
//! they show on the same timeline.
//! `asking` lists the calls waiting for the operator's answer. `command` is what an
//! agent runs to reach this app, ready for a shell, or null with `problem` saying why
//! none can. A `stop` also refuses every call still asking, and holds agents' moves
//! until an `allow_agents`: `held_since_ns` says since when, and is null while agents
//! may move within the rules. Agents may look while held.
//!
//! An episode is a named stretch of a machine's time, to come back to (see
//! `disrupt_recorder::Episode`): `{"episode","name","t0_ns","t1_ns","note","by"}`,
//! where `episode` is its number, `note` says what happened in as many lines as it
//! takes, and `by` is `operator` or the name of the agent that marked it (agents mark
//! them through their own tools, not here). One is marked over a stretch already past,
//! live or while a recording is played back, on the machine that connection shows; or
//! begun now and ended later, which only a live connection may do. Naming, noting and
//! deleting one are as open to a recording played back as marking it. The one begun and not yet ended
//! is `{"episode","name","machine","started_ns"}`, or null. Each recording is listed
//! with the episodes that have any part in it, and one made on its own that has any
//! is not deleted to make room.
//!
//! A `frame` request shows the most recent `span_ns` by default. Adding
//! `"t1_ns":"1763000000000000000"` ends the window at that time instead.
//!
//! A `read` request is for reading numbers off a plot, at full precision rather than
//! the `f32` a frame carries. For each signal, `at_start` and `at_end` are the newest
//! samples taken at or before `t0_ns` and `t1_ns`, as `{"t_ns":"…","value":…}`, and
//! `summary` is `{"count","min","max","mean"}` over the samples from one to the other,
//! both included. Any of the three is `null` when it does not exist, and a sample's
//! `value` is `null` where the signal has a gap. See `disrupt_engine::Reading`.
//!
//! A `profile` request sums the call-stack samples taken from `t0_ns` up to `t1_ns`
//! into one call tree, for a flame graph. Each call has its `name`, the samples taken
//! in the call itself (`self`) and what it called, the most sampled first. See
//! `disrupt_engine::CallNode`.
//!
//! A signal's `source` is the address of the machine it was read from, or empty for
//! signals made up inside this app.
//!
//! `connect` starts connecting to a viam-server and replies before that finishes;
//! ask for `machine` to follow how it goes. `state` is one of `idle`, `connecting`,
//! `connected` and `reconnecting`. `problem` says why the last attempt failed or the
//! connection was lost. `session` says whether viam-server will stop what this app set
//! moving if the app goes quiet. An API key, given as `key_id` and `key` together, is
//! kept by the engine for that address while it runs, so connecting again by address
//! alone presents it again; only its id is ever sent back. `key_problem` is `needed`
//! or `refused` while the last attempt failed for want of a working key, else null. See
//! `disrupt_machine::Connector`. Connecting is a
//! control request carried here, not by a Tauri command, so the same UI drives it in
//! the desktop window and in a browser under test.
//!
//! `control` tells one component what to do. The reply comes when it is done, which
//! for a move over a distance is when the move ends, so it may come after replies to
//! later requests; match replies by `id`. Every other request is answered in order.
//! A stop wins over any move asked for before it, even one that has not reached the
//! machine yet: the move's reply is then an error, `GoFor was stopped`.
//! `command` is named by `do`, with the numbers it needs, in viam-server's units:
//!
//! | `do` | Numbers |
//! |---|---|
//! | `stop` | none; stops any component that moves |
//! | `motor_power` | `power`, -1 to 1 |
//! | `motor_go_for` | `rpm`, `revolutions` |
//! | `motor_go_to` | `rpm`, `position` in revolutions |
//! | `motor_rpm` | `rpm` |
//! | `servo_move` | `angle` in whole degrees |
//! | `base_velocity` | `linear` mm/s, `angular` °/s |
//! | `base_power` | `linear`, `angular`, each -1 to 1 |
//! | `base_straight` | `distance` in whole mm, `speed` mm/s |
//! | `base_spin` | `angle` °, `speed` °/s |
//! | `gripper_open`, `gripper_grab` | none; after a grab, `holding` says whether it holds something |
//! | `arm_joints` | `positions`, one per joint from the base out |
//! | `arm_pose` | `x`, `y`, `z` in mm; `o_x`, `o_y`, `o_z`, the direction the end points; `theta` ° about it |
//! | `gantry_move` | `positions` in mm and `speeds` in mm/s, one of each per axis |
//! | `gantry_home` | none |
//! | `switch_set` | `position`, counted from 0 |
//! | `button_push` | none |
//! | `board_gpio` | `pin`, `high` true or false |
//! | `board_pwm` | `pin`, `duty` 0 to 1 |
//! | `board_pwm_frequency` | `pin`, `hz` |
//! | `board_analog_write` | `pin`, `value` as the board's converter takes it |
//! | `input_event` | `control` such as `ButtonSouth` or `AbsoluteX`; `event` such as `ButtonPress`, `ButtonRelease` or `PositionChangeAbs`; `value`, 0 or 1 for a button, -1 to 1 for an axis |
//!
//! A stop does not overtake a command to something that cannot move (a switch, a
//! button, a board's pin, an input controller); it finishes. `do_command` is placed among stops like
//! `control`, since a driver may move something in answer.
//!
//! Commands run in the machine connection's session, so viam-server stops what they
//! started if the app goes quiet. See `disrupt_machine::Command`.
//!
//! Every camera of a machine on this computer (reached at a loopback address) is taken
//! on its own, whether or not anything shows it: `disrupt_machine::KEPT_PER_SECOND`
//! times a second, and while a renderer shows it live, as fast as it answers up to
//! `disrupt_machine::SHOWN_PER_SECOND`. A machine across a network has a camera taken
//! only while something wants it, since its pictures cross the link the commands
//! share: while a renderer shows it live, while any connection's last `on_screen`
//! named it, or while a recording by hand (`record`) is on, which takes every camera.
//! A connection's `on_screen` is forgotten when it closes. A renderer that may show a
//! camera's picture of a moment past, not only live ones, says so with `on_screen` for
//! as long as the camera is on screen. Each picture is timed when the camera says it
//! took it (see `disrupt_machine::Connector::next_picture`), kept in memory, and
//! written into the recordings.
//!
//! Commands, `do_command`, plans run, stops and the session's heartbeats travel on a
//! connection to the machine of their own, in the same session, so a picture or point
//! cloud on its way never holds one up.
//!
//! `image` gives a camera's newest picture and is answered out of order, like
//! `control`, so a slow camera never holds up a frame. A renderer showing a camera live
//! gives `"after_ns":"…"`, the time of the picture it has, and is answered as soon as
//! the camera has a newer one, then asks again; that request is also what says the
//! camera is shown. The reply is a binary message, told apart
//! from a frame by its first four bytes, `DPC1`: the request's id, when the picture was
//! taken, a JSON header `{"source","mime","sources"}` and the picture as the camera
//! encoded it, usually JPEG. `sources` names every sensor the camera answered with,
//! such as `color` and `depth`, so the others can be asked for by name. The layout is
//! in `picture.rs`, and `fixtures/picture.bin` holds one for the decoder's tests.
//!
//! A vision service (`rdk:service:vision`) finds things in a camera's pictures. An
//! `image` naming one with `vision` has the service take the picture and say what it
//! found in it, in one call, so the boxes and labels in the header belong to exactly
//! that picture. While a camera is shown through a service, every picture of it is
//! taken through the service. The service sees the camera's first sensor, so `source`
//! is not used with it. When the service fails, the camera's own picture is sent, and
//! the header's `vision` says why in `problem`. Such a picture is kept, recorded and played back
//! with what was found in it. `vision` lists the services whose configuration names
//! the camera, which any of them may still be asked about. See
//! `disrupt_machine::Connector::look`.
//!
//! Every picture taken is kept in memory for a while, up to
//! `disrupt_machine::PICTURE_MEMORY` and only of the machine connected now, so `image`
//! with `"at_ns":"…"` gives the newest one taken by then instead of asking the camera,
//! which is how a paused timeline shows what a camera saw, shown or not, while it was
//! taken.
//! `cameras` names the machine's cameras, or a recording's.
//!
//! `cloud` asks a camera for its point cloud and is answered out of order, like
//! `image`. A view says how many `points` it can show, no more than its pixels, and
//! is sent at most that many, and never more than
//! `disrupt_engine::cloud::MOST_POINTS`: the engine thins the cloud on a voxel grid,
//! keeping one real point of each voxel (see `disrupt_engine::cloud`). The reply is a
//! binary message starting `DCL1`: the request's id, when the cloud was taken, how
//! many points are sent and how many the cloud had, the edge of the voxels in metres
//! (0 when nothing was left out), then each point's x, y and z in metres as `f32`,
//! from byte 32 so they can be viewed as a `Float32Array` where they arrive, and its
//! red, green and blue when the cloud has colour. The layout is in `cloud.rs`, and
//! `fixtures/cloud.bin` holds one for the decoder's tests.
//!
//! A cloud is taken only when asked for. One every half second a camera is kept,
//! thinned to `disrupt_engine::cloud::KEPT_POINTS`, within
//! `disrupt_engine::cloud::CLOUD_MEMORY`, and written into the recording; `cloud`
//! with `"at_ns":"…"` gives the newest of those taken by then. `clouds` names the
//! cameras that say they give point clouds, or a recording's cameras that have them.
//!
//! # Recordings
//!
//! While a machine is connected, the engine records it on its own, when it was started
//! with a folder to record into (see `disrupt_recorder`): `recording` says what is
//! being written, with `auto` the recording made on its own and `named` one the
//! operator started with `record` and ends with `end_recording`. `folder` is null when
//! recording is turned off. A `control`, `do_command` or `stop` sent here is written
//! into the recording, and so is every picture an `image` request is answered with.
//! `recordings` lists the files; `file` is how each is named in every other request.
//! Those made on their own may be deleted to make room; `keep` moves one out of reach
//! of that, and keeping the one being written finishes it and starts another at once.
//! `t0_ns` and `t1_ns` are when its first and last messages were written, unknown
//! while `writing`. `problem` says why a file cannot be played back.
//!
//! A recording is played back on a connection of its own, opened with
//! `&recording=<file>` after the token, URL-encoded. If it cannot be opened, the
//! connection says so in one `error` and closes. Otherwise it answers `catalog`,
//! `frame`, `read`, `logs`, `calls`, `image` and `cloud` from the recording; `image`
//! and `cloud` then take `"at_ns":"…"` and give the newest picture or cloud taken by
//! then, or at the recording's end without it. Anything that would change the machine, the agents' rules or the
//! recordings is refused there, except `stop`, which always reaches the machine
//! connected now.
//!
//! # Tuning a control loop
//!
//! An encoded motor's control loop runs in viam-server, with its gains in the
//! configuration, so `gains`, `set_gains` and `auto_tune` are only for a machine this
//! app runs (see `disrupt_machine::Connector::step`). `set_gains` saves the file and
//! answers once viam-server's log says the motor was rebuilt. `step` asks the motor for
//! `rpm` from rest, holds it for `seconds` (at most 30), stops it, and answers with its
//! speed, measured from its position, from a little before the step to half a second
//! after, in milliseconds from the step, at most two for each of 400 equal spans of it,
//! with the measures defined in `disrupt_engine::step`; a measure that does not exist
//! is null. `sampled` says the position was read on the machine by Disrupt's sampler,
//! and the speed measured over a shorter window for it. A stop ends a step at
//! once, even one asked for just before it, and its reply is then the error `the step
//! was stopped`. `auto_tune` sets the gains to zero, which makes viam-server tune the
//! loop, driving the motor for about ten seconds, and a stop does not end that; it
//! answers once the gains found are saved. All four take seconds and are answered out
//! of order.
//!
//! `run` starts viam-server from a configuration file on this computer and connects
//! to the address it serves on, dropping any machine connected before. It is refused
//! when something else already answers at that address, since that is what would be
//! reached. The `machine`
//! reply then carries `"run":{"config","running","exit"}`: the file, whether it is
//! still running, and how it ended if it stopped by itself; `run` is null for a machine
//! this app did not start. Disconnecting stops it, and so does the app ending.
//!
//! Earlier versions of that configuration are kept when the engine was started with a
//! folder for them (see `disrupt_machine::ConfigVersions`): one each time the text
//! differs from the newest kept, as `save_config` writes it (`source` `here`), and as
//! it is found in the file when run, read with `config` or about to be saved over
//! (`file`), so a change made by an editor is kept too. `kept` is false when none are.
//! `config_version` gives one back by its `t_ns`; putting it back is saving it.
//!
//! `change_config` makes its changes to the configuration as it is read now and,
//! with `save`, saves the result as `save_config` does, so versions are kept the same
//! way. Without `save` it only says what would be saved, for a diff. Given `base`, the
//! text the changes were made against, it is refused when the configuration says
//! anything else now, so a change made elsewhere meanwhile is never written over.
//!
//! A machine started anywhere else has a log and a configuration here too when
//! Disrupt's access service runs on it (`disrupt:robot:access`, in `modules/robot`):
//! the `machine` reply's `access` is then `{"service","log_file","log_problem",
//! "config_file","config_problem","editable","edit_problem"}`, null without it. Its log
//! is read as it grows and answers `logs` like a log read here; `config`,
//! `save_config` and the versions work through it, except that `save_config` is
//! refused, saying why, when `editable` is false.
//!
//! Only a machine started by `run` has a log and a configuration to edit, because
//! viam-server's API offers neither. `logs` gives the newest `limit` entries (500 when
//! left out) written from `t0_ns` to `t1_ns`, oldest first, with `total` saying how
//! many the stretch holds. `level` is `debug`, `info`, `warn` or `error`; `fields` is
//! viam-server's own JSON for the entry, or null. `save_config` writes the file, which
//! viam-server notices and applies itself, or starts viam-server again when the address
//! it serves on changed. `run`, `save_config` and `change_config` may take seconds, and are answered
//! like `control`, out of order. See `disrupt_machine::Connector::run`.
//!
//! # How each part stands
//!
//! The `machine` reply's `health` is what viam-server last said about each part while
//! connected (see `disrupt_machine::Health`), asked every two seconds, and null before
//! it has said, while the machine cannot be asked, and from a viam-server too old to
//! say: `{"starting","parts":[{"api","name","state","error","since_ns"}],"modules":
//! [{"name","state","error","failures","restarts","since_ns"}]}`. A part's `state` is
//! `unconfigured`, `configuring`, `ready`, `removing` or `unhealthy`; a module's is
//! `pending`, `starting`, `ready`, `unhealthy` or `closing`. A part that failed is
//! listed here with its `error`, though it is not among `resources`. `failures` is
//! viam-server's count of failed starts in a row; `restarts` is how often this app
//! has seen the module started again since connecting, which is how a module that
//! crashes once running shows, since viam-server restarts it at once. `since_ns` is
//! viam-server's time for the last change, by the machine's clock.
//!
//! `health_changes` gives the newest `limit` of those changes from `t0_ns` to `t1_ns`,
//! oldest first: each part or module that `failed`, `recovered`, or was `restarted`,
//! at viam-server's time for it. `api` is the part's kind, null for a module; `error`
//! is why it failed, for a failure. A recording keeps none, so one played back answers
//! with none.
//!
//! # A shell on the machine
//!
//! `shell_open` starts a shell on the machine through its shell service called
//! `service` (`rdk:service:shell`, which viam-server has built in but runs only when
//! its configuration lists it), in a terminal `cols` characters across and `rows`
//! down (see `disrupt_machine::Shell`). `shell_write` types `data` into it as a
//! terminal sends keys: `\r` for Return, `\u0003` for Ctrl-C, escape sequences for
//! the arrows. `shell_resize` says the terminal's size changed. `shell_read` is
//! answered once the shell has written something, with all it has written by then,
//! escape sequences and all, so a renderer asks again as each answer arrives, as for a
//! camera; `ended` then says how the shell ended (`the shell exited`, `lost the
//! machine`, `closed`, or what viam-server said), and the shell is gone. Opening and
//! reading are answered out of order; typing is answered in order, so it arrives as
//! typed.
//!
//! Shells belong to the connection that opened them, at most eight at once, and close
//! when it does, so a window that closes or reloads leaves none running. `shell_close`
//! types Ctrl-C into it, to stop what runs in the foreground, then ends it, since
//! viam-server never ends a shell by itself; reads go on giving what it writes until
//! one says it ended, `closed`. Typing into it is refused from the moment it is closed. Nothing typed is recorded or logged: it may hold a
//! password. A recording's connection has no shells.
//!
//! # The assistant
//!
//! The assistant built into the app is the person's own Claude Code or Codex, started
//! by the engine with the sign-in it already has and given this app's agent tools over
//! the same pipe (see `disrupt_assistant`), so its calls go through agent access like
//! any other agent's, under the operator's rules and on the record, and it counts as an
//! agent connected while it runs. `assistant_start` refuses with the places looked when
//! the program is not installed. `assistant_models` starts the program to ask which
//! models it offers (Claude Code's aliases, Codex's models it does not hide) and keeps
//! the answer ten minutes; nothing is asked of a model.
//!
//! A conversation is a list of events, read from any point with `assistant_read`, which
//! is answered once there is something after `after` and gives `next` to read from: `said`
//! (`text`, the person), `text` (`text`, the next piece of the answer), `thinking`
//! (`text`, the next piece of what it thought, as far as its program shows), `tool`
//! (`call`, `name`, `arguments`) and `tool_done` (`call`, `ok`, `text`, the start of what
//! the tool said; `data`, its structured answer when under 128 KB; `pictures`, each
//! `mime` and base64 `data`), `done` (`stopped`, `error`) when an answer ends, and `ended` (`reason`) when the
//! program has gone, after which reads answer at once with nothing more.
//!
//! Conversations belong to the connection that started them, at most four going at once,
//! and end when it does. A recording's connection has no assistant.
//!
//! # Dashboards
//!
//! A dashboard is a page of panels tiled side by side, which a person arranges for a
//! machine (see `disrupt_dashboards`): `{"id","name","layout"}`, where `layout` is null
//! for one with no panels yet, or a node. A node is `{"kind":"split","direction":"row",
//! "children":[node…],"sizes":[…]}`, sharing its room side by side (`row`) or one above
//! another (`column`) in the shares `sizes` gives, which are kept adding up to 1; or
//! `{"kind":"tabs","panels":[panel…],"active":0}`, panels shown one at a time. A panel
//! is `{"kind","id",…}`: `scene`; `plot` and `readings` with `signals`, names as the
//! catalog gives them; `camera` with `camera`; `control` with `component`; and `log`.
//! Each machine's are one file in a folder of this computer, named after the machine's
//! address, so they outlast the app; agents read and write the same files (see
//! `disrupt_agent::Tools`). They change nothing on a machine, so a connection that plays
//! back a recording may change them too. All four requests read or write files and are
//! answered out of order.
//!
//! # The source
//!
//! The data link has one source at a time besides the machine connection (see
//! `disrupt_live`): foxglove_bridge or anything else that serves the Foxglove WebSocket
//! protocol, rosbridge on ROS 1 or ROS 2, or recordings (MCAP, ROS 1 bags, ROS 2 `.db3`,
//! PX4 ULog, on this computer or at an `http(s)://` URL, several merged by log time). A
//! live source is reached from here, never from the webview, so the window's security
//! policy is not involved. It belongs to the data link and outlives a renderer.
//! `source_open` for a live source replies at once; `state` is `idle`, `connecting`,
//! `connected` or `reconnecting`, and `problem` says why the last attempt failed or the
//! connection was lost. A connection that drops is reached for again, from a quarter of
//! a second to five seconds apart, for as long as the source is open. Files open paused
//! at their start.
//!
//! **Panels.** Every panel's Rust side is a processor (`disrupt_live::processor`), named
//! in `source_ask`. A panel says which topics it needs with `source_want` (a topic is
//! subscribed to only while some panel wants it, and a renderer's panels' wants go when
//! its connection closes; `rate_hz` is null for a live topic nothing wants) and asks its
//! processor with `source_ask`. `epoch` counts every time the processors started over:
//! a seek, another source opened, a live connection made again. A panel that sees it
//! change throws away what it drew from before. Raw Messages is `raw_messages`
//! (`{"topic","after","open"}` → the topic's latest message cut down for the screen),
//! Plot is `plot` (`{"paths":[…]}` → the engine signal each path's numbers go to, whose
//! source is the source's `name`, so `catalog`, `frame` and `read` serve it like any
//! other; `{"check":"…"}` → the path checked and completed as it is typed, offsets in
//! UTF-16 units as JavaScript counts).
//!
//! **Playback**, for files: `playing`, a `seek_ns` kept within the recording, a `speed`
//! from 0.01 to 5, `looping`, and a `range_ns` that holds playback to a stretch: playing
//! from outside it starts at its start, and at its end playback pauses, or loops to its
//! start. A seek starts the processors over and gives each
//! wanted topic's latest message at or before the new time. `at_ns` is where the clock
//! was when asked; a renderer runs its own clock from it at `speed` while `playing`.
//!
//! **Acting** on a live source: a message is published as JSON with its type's field
//! names, encoded as the channel requires (JSON where the server takes it, otherwise
//! `ros1` or `cdr` from the type's definition); a refusal is an `error` saying why, with
//! the server's own reason. `source_stop` publishes a zero velocity on every topic this
//! app advertised as one (`Twist`, `TwistStamped`) and unadvertises everything it
//! published, saying what it did, what failed, and that it cannot stop anything else.
//!
//! A problem's `level` is `info`, `warning` or `error`; its `kind` is `status` (the
//! server's own, gone when it takes it back; rosbridge's refusals and warnings from its
//! log), `lost` (a stretch without a connection, `until_ns` null while it lasts),
//! `keeps_one` (a ROS 2 bridge keeping one message per topic, read from its
//! `get_parameters` service the first time it is connected to and remembered, since the
//! bridge sends nothing to anyone while it answers), `bridge_unchecked` (that bridge
//! could not be asked, and why), `unreadable`, `duplicate`, `decoding` (with
//! `count`), `late` (messages that came after a later one and are left out of a plot),
//! `held_back` (this app stopped reading the server from `from_ns` to `until_ns`,
//! `count` times, and it may have dropped messages then), `fell_behind` (a panel's
//! processor could not keep up, so messages were left out of it) or `file` (a file that
//! had to be read through, or could not be read). `action` is what the person can do
//! about it from the list, or null: `check_bridge` (on `keeps_one` and
//! `bridge_unchecked`) is `source_check_bridge`, and `checked_ns` says when the bridge
//! was last asked, null when it could not be.
//!
//! These requests are answered out of order, like `image`; match replies by `id`.
//!
//! # Machines this app made
//!
//! The home screen can make a machine to run on this computer: a configuration file
//! written into a folder the engine was started with (see
//! `disrupt_machine::MadeMachines`), which `run` then starts like any other. `folder`
//! is null when there is none, and then nothing can be made. A machine serves on
//! `localhost`, on a port no other made machine has and nothing held when it was made.
//! With `simulated` parts it has one of viam-server's fake components of each kind;
//! with `none`, nothing. A machine's `address` is null, and `problem` says why, when its
//! file is not a configuration. `delete_machine` is refused for the machine open now.
//! All three read or write files and are answered out of order; a recording's
//! connection refuses the two that change something.
//!
//! # Video export
//!
//! A range of the recording open, with the dashboard as laid out, to MP4 (H.264) or GIF
//! (`disrupt_video_export`, whose top says how the frames are made). The window starts
//! an export, waits while it is `preparing`, then for each frame steps playback to the
//! frame's moment with `video_export_step`, draws the dashboard and sends its pixels as
//! binary, waiting for each frame's reply before the next, and ends with
//! `video_export_finish`. An export belongs to the connection that started it, one at
//! a time, and is cancelled when that connection ends; it is written to a hidden file
//! beside `path`, renamed into place once whole. MP4 needs Cisco's own OpenH264
//! library, fetched by the engine (never the window) on the first MP4 export into a
//! folder of the app's data and checked against the hash Cisco published; an engine
//! with no such folder refuses MP4 and says so. A frame is at most 16 MiB, the
//! WebSocket's largest frame: 2560 × 1600 pixels.
//!
//! Absolute timestamps cross the JSON boundary as decimal **strings**, because
//! nanoseconds since 1970 do not fit in a JavaScript number without losing precision.

mod assistants;
mod calibration;
mod cloud;
mod drawn;
mod layouts;
mod motion;
mod picture;
mod platform;
mod protocol;
mod scene;
mod segments;
mod shells;
mod source;
mod source_look;
mod video;
mod video_export;
mod vision;

use std::net::SocketAddr;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

pub use disrupt_live::{BridgeChecks, EventBook};
pub use protocol::{Agents, Link};
use protocol::{Reply, View};
pub use video_export::Codecs;

/// Accepts renderer connections on `listener` forever, answering from `link`: its
/// engine, its machine connection and its agent desk.
///
/// Returns only if the listener itself fails. A failure on one connection is logged
/// and ends that connection alone.
pub async fn serve(link: Arc<Link>, listener: TcpListener, token: Arc<str>) -> std::io::Result<()> {
    serve_remembering(link, listener, token, Arc::new(BridgeChecks::off())).await
}

/// As [`serve`], remembering what each ROS 2 foxglove_bridge says about how many
/// messages it keeps in `checks`, so that a bridge is asked once and not on every
/// connection (asking stops it sending to everyone for about a second).
pub async fn serve_remembering(
    link: Arc<Link>,
    listener: TcpListener,
    token: Arc<str>,
    checks: Arc<BridgeChecks>,
) -> std::io::Result<()> {
    serve_keeping(link, listener, token, checks, Arc::new(EventBook::off())).await
}

/// As [`serve_remembering`], keeping the events made for recordings in `events`.
pub async fn serve_keeping(
    link: Arc<Link>,
    listener: TcpListener,
    token: Arc<str>,
    checks: Arc<BridgeChecks>,
    events: Arc<EventBook>,
) -> std::io::Result<()> {
    serve_exporting(
        link,
        listener,
        token,
        checks,
        events,
        Arc::new(Codecs::off()),
    )
    .await
}

/// As [`serve_keeping`], keeping Cisco's H.264 library for video export in `codecs`.
pub async fn serve_exporting(
    link: Arc<Link>,
    listener: TcpListener,
    token: Arc<str>,
    checks: Arc<BridgeChecks>,
    events: Arc<EventBook>,
    codecs: Arc<Codecs>,
) -> std::io::Result<()> {
    // The source, shared by every renderer and kept while serving.
    let sources = Arc::new(disrupt_live::Sources::keeping(
        Arc::clone(&link.engine),
        checks,
        events,
    )?);
    // Ends when serving does.
    let recording = tokio::spawn(video::record_pictures(
        Arc::clone(&link.connector),
        Arc::clone(&link.recordings),
    ));
    let _recording = AbortOnDrop(recording);
    loop {
        let (stream, peer) = listener.accept().await?;
        let link = Arc::clone(&link);
        let sources = Arc::clone(&sources);
        let token = Arc::clone(&token);
        let codecs = Arc::clone(&codecs);
        tokio::spawn(async move {
            if let Err(error) = handle_connection(link, sources, codecs, stream, &token).await {
                tracing::debug!(%peer, %error, "connection ended");
            }
        });
    }
}

/// Ends a task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Returns true when the request's query string carries `token=<expected>`.
fn has_valid_token(request: &Request, expected: &str) -> bool {
    request.uri().query().is_some_and(|query| {
        query
            .split('&')
            .filter_map(|pair| pair.strip_prefix("token="))
            .any(|given| given == expected)
    })
}

/// The recording a connection asks to play back, from `recording=<file>` in its
/// query string, or `None` for the live machine.
fn recording_asked_for(request: &Request) -> Option<String> {
    request.uri().query().and_then(|query| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix("recording="))
            .and_then(percent_decode)
    })
}

/// A value from a query string as it was before a browser encoded it: `%XX` is a
/// byte and `+` a space. `None` when it does not decode to UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        match first {
            b'%' => {
                let hex = after.get(..2)?;
                let hex = std::str::from_utf8(hex).ok()?;
                bytes.push(u8::from_str_radix(hex, 16).ok()?);
                rest = &after[2..];
            }
            b'+' => {
                bytes.push(b' ');
                rest = after;
            }
            byte => {
                bytes.push(byte);
                rest = after;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

async fn handle_connection(
    link: Arc<Link>,
    sources: Arc<disrupt_live::Sources>,
    codecs: Arc<Codecs>,
    stream: TcpStream,
    token: &str,
) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    // Frames are latency-sensitive and already batched; do not let the kernel hold them.
    let _ = stream.set_nodelay(true);
    let peer: Option<SocketAddr> = stream.peer_addr().ok();

    let mut recording = None;
    #[expect(
        clippy::result_large_err,
        reason = "the error type is fixed by tungstenite's handshake callback signature"
    )]
    let authorise = |request: &Request, response: Response| {
        if has_valid_token(request, token) {
            recording = recording_asked_for(request);
            Ok(response)
        } else {
            tracing::warn!(?peer, "rejected connection with a missing or wrong token");
            let mut refusal = ErrorResponse::new(Some("invalid token".to_owned()));
            *refusal.status_mut() = StatusCode::UNAUTHORIZED;
            Err(refusal)
        }
    };
    let mut socket = tokio_tungstenite::accept_hdr_async(stream, authorise).await?;
    tracing::debug!(?peer, "renderer connected");

    // Every shell this connection opens is closed when it ends, however it ends, and
    // the cameras it has on screen are forgotten.
    let mut live = protocol::Live::new(&link.connector);
    // The assistant's tools look at the source this connection's panels show.
    live.assistants = assistants::Assistants::looking_at(Arc::clone(&sources));
    let _closing = shells::CloseOnDrop(live.shells.clone());
    let _ending = assistants::CloseOnDrop(live.assistants.clone());
    // What this renderer's panels want of the source, taken back when it goes.
    let viewer = Arc::new(sources.viewer());
    let view = match recording {
        None => View::Live(live),
        Some(file) => {
            let recordings = Arc::clone(&link.recordings);
            let opened = tokio::task::spawn_blocking(move || {
                recordings.open(&file).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|_| Err("opening the recording failed".to_owned()));
            match opened {
                Ok(replay) => View::Recording(Arc::new(replay)),
                Err(problem) => {
                    // Said once, then the connection ends: there is nothing to show.
                    let message = serde_json::json!({
                        "type": "error",
                        "id": null,
                        "message": format!("cannot play back the recording: {problem}"),
                    });
                    socket
                        .send(Message::Text(message.to_string().into()))
                        .await?;
                    socket.close(None).await?;
                    return Ok(());
                }
            }
        }
    };

    // Replies to requests that run long, such as a motor turning ten revolutions, come
    // back through here when they finish, so they never hold up a frame or a stop.
    let (finished, mut later) = mpsc::unbounded_channel::<Reply>();
    // The video this window exports, cancelled when it goes.
    let exporting = Arc::new(video_export::Session::new(codecs, finished.clone()));
    loop {
        let reply = tokio::select! {
            message = socket.next() => {
                let Some(message) = message else { break };
                let text = match message? {
                    Message::Text(text) => text,
                    // A frame of a video being exported; nothing else comes as binary.
                    Message::Binary(bytes) => {
                        let exporting = Arc::clone(&exporting);
                        let finished = finished.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Some(Some(reply)) = exporting.frame(&bytes) {
                                let _ = finished.send(reply);
                            }
                        });
                        continue;
                    }
                    // Pings are answered by the library.
                    _ => continue,
                };
                if let Some(asked) = video_export::parse(text.as_str()) {
                    match asked {
                        Err(reply) => reply,
                        Ok(request) => {
                            let exporting = Arc::clone(&exporting);
                            let sources = Arc::clone(&sources);
                            let finished = finished.clone();
                            tokio::task::spawn_blocking(move || {
                                if let Some(reply) = exporting.answer(&sources, request) {
                                    let _ = finished.send(reply);
                                }
                            });
                            continue;
                        }
                    }
                } else if let Some(asked) = platform::parse(text.as_str()) {
                    match asked {
                        Err(reply) => reply,
                        Ok(request) => {
                            let finished = finished.clone();
                            tokio::spawn(async move {
                                let _ = finished.send(platform::answer(request).await);
                            });
                            continue;
                        }
                    }
                } else if let Some(asked) = source::parse(text.as_str()) {
                    match asked {
                        Err(reply) => reply,
                        Ok(request) => {
                            let answering = source::answer(
                                Arc::clone(&sources),
                                Arc::clone(&viewer),
                                Arc::clone(&link.recordings),
                                request,
                            );
                            let finished = finished.clone();
                            tokio::spawn(async move {
                                let _ = finished.send(answering.await);
                            });
                            continue;
                        }
                    }
                } else {
                match protocol::parse(text.as_str()) {
                    Err(reply) => reply,
                    Ok(request) if request.runs_long() => {
                        let answering = protocol::start(&link, &view, request);
                        let finished = finished.clone();
                        tokio::spawn(async move {
                            let reply = answering.await;
                            // Fails only once the renderer has gone, which leaves no one
                            // to tell.
                            let _ = finished.send(reply);
                        });
                        continue;
                    }
                    Ok(request) => protocol::answer(&link, &view, request).await,
                }
                }
            }
            Some(reply) = later.recv() => reply,
        };
        let outgoing = match reply {
            Reply::Text(json) => Message::Text(json.into()),
            Reply::Binary(bytes) => Message::Binary(bytes.into()),
        };
        tracing::trace!(bytes = outgoing.len(), "reply sent");
        socket.send(outgoing).await?;
    }
    // Cancelling an export waits for its thread, so it is let go of where that may block.
    tokio::task::spawn_blocking(move || drop(exporting));
    Ok(())
}
