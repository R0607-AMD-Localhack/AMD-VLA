# Cup run: local vision drives the robot to a paper cup

Stage line: “The laptop sees the cup. The robot drives to it. Nothing goes to the cloud.”

The teammate is [mischa-robots](https://github.com/mischa-robots). The body is the tracked robot in the room: two cameras as eyes, a front claw, and eight wheels, four on each caterpillar track. The brain is AMD-VLA on the Ryzen AI 9 HX 370: `Gemma-4-E2B-it-GGUF` through Lemonade, one GAIA tool named `grab_the_cup`. The body API is robot-drive on the Jetson.

About four hours are left. One behavior, rehearsed on a clear floor.

![The robot: two eye cameras, a front claw, and caterpillar tracks, with the paper cup in front.](robot.jpg)

## What the robot actually is

From [robot-control](https://github.com/mischa-robots/robot-control) and [agentic-robot](https://github.com/mischa-robots/agentic-robot):

- Jetson Nano on the back, Ubuntu, I2C, PCA9685
- Eight wheels, four per side, geared into two tracks. `agentic-robot` drives Motor1 as the whole left track and Motor2 as the whole right track. Do not command eight motors. Speeds below `0.5` are forced to stop because this robot is heavy and a slow stall can burn a motor. Pulses will lurch. Keep them short.
- Two eye cameras. The robot-drive Rust API serves each one as its own 640×360 JPEG at `/api/v1/camera/left` and `/right`. Use the left one. Do not build a new stereo pipeline.
- The claw is a separate grey motor on the front. `drive` does not close it. Ask Mischa which channel or servo command he already uses, and wrap that as `grab()` and `open()`. Do not invent a new gripper mechanism.

The demo sequence is fixed. Creep until the cup is centered and near, stop the tracks, then close the claw once. The model never chooses a wheel speed or a claw angle.

## Split

Two repos. The Jetson does not run a model. The laptop does not talk to I2C.

**robot-drive** runs on the Jetson. Its Rust API (`--features pca9685,cameras`, port 8000) owns all four motors and both cameras. The `agentic-robot` daemon must not run, because it would hold the same sensors and motor board. `python3 drive_server.py` listens on port 8081, finds the cup in the camera JPEG, and forwards clamped pulses to the Rust API.

- `GET /frame` returns the left camera JPEG.
- `GET /look` uses the OpenCV already on the robot. It waits for a left camera frame taken after the last stop, returns the box, the crop, and the eye with the rectangle drawn.
- `POST /drive` with `{"left", "right", "seconds"}` turns any speed under `0.5` into stop, pulses for at most one second, then stops.
- `POST /stop` stops all four motors.
- `POST /grab` closes the gripper motor (M3) for `GRIP_SECONDS` through the motor API. The laptop never reaches the motor API itself.

**AMD-VLA** runs on the HX 370. `python3 grab_cup.py` calls `/look`, asks Gemma whether the crop is a cup, and posts one pulse. It does not install OpenCV. `ROBOT` defaults to `http://jetson:8081`. GAIA’s `grab_the_cup` tool calls that same function.

## Why this can win

Every other team will show a chatbot. A robot that rolls up to a cup in the room is the demo. The AMD half is still real: the picture is classified on the HX 370, the tool call is local, and the Jetson finds the box with its own OpenCV and then receives motor numbers.

Do not turn off the link between the laptop and the Jetson. That link is the robot. Turn off internet, or show Lemonade bound to `127.0.0.1`, and say the frame never left the room.

## How the box is found

The robot-drive API serves each camera as its own 640×360 JPEG. Use the left one only. One eye, one cup. Sending the stereo pair to a model makes it see two cups.

The box is computed in OpenCV on the Jetson, on that 640×360 image. OpenCV is already on the robot. Gemma does not emit pixel coordinates. A 2B vision model will invent them. `GET /look` returns the box, the crop, and the eye with the rectangle drawn.

The cup is a light paper cup on a brown wooden floor. On the left-eye image:

1. Convert to HSV. Keep pixels that are bright and low-saturation (white and light gray). Drop the top third of the frame so the ceiling and the laptop stay out.
2. Take the largest remaining contour. Its bounding box is `(x, y, w, h)`.
3. If that contour is smaller than about 0.3% of the eye (`MIN_AREA`), there is no cup. A 9 cm cup 1 m away is only about 0.6% of the eye, so a 2% cutoff would hide the cup until the robot is half a meter from it.
4. From the box, code fills the three fields the drive table uses:
   - `horizontal`: center of the box compared with the eye width. Below 0.40 is left, above 0.60 is right, otherwise center.
   - `distance`: height of the box compared with the eye. `NEAR_H` defaults to 0.28 and `NEAR_BOTTOM` defaults to 0.55. A box is near when its height is at least `NEAR_H` and its bottom is below `NEAR_BOTTOM` of the eye.
5. Draw that rectangle on the eye image in the GUI, with the center marked. That picture is what the judges see.

Lemonade still has a job. The Jetson already cropped the box. Gemma sees that crop and answers one question.

On an empty lane, `POST /floor` on robot-drive saves that eye and removes those bright pixels from later masks. With the cup where the claw can reach, `python3 grab_cup.py --reach` prints `NEAR_H` and `NEAR_BOTTOM` for that photo. Export them before the grab run. The same ratios print on every confirmed cup during the loop.

## The model

The call is one typed decision. The crop goes in. The only answers are `{"cup": true}` and `{"cup": false}`. A false answer means the blob was a highlight or a cable, so the loop treats the frame as “no cup” and turns. Code drives. A paragraph does nothing here.

That is the same shape as Jev, TypeSafe’s decision model: state in, a choice you already wrote down out. Jev’s weights are not published, and the API leaves the laptop, so the demo does not call it. The open vision copies are QwenJev, which sits on Qwen3.5-4B, and jev-visual, which scores Qwen3.5-0.8B on Apple Silicon with MLX. The HX 370 cannot run that MLX server. Laya, kev, and Julia decide on text.

Pull one Lemonade vision model:

```bash
lemonade pull Gemma-4-E2B-it-GGUF
```

On the current catalog that id is 4.09 GB, recipe `llamacpp`, tagged vision. `grab_cup.py` already sends it as `LEMONADE_MODEL`. `Gemma-4-E2B-it-NPU` and `Gemma-4-E4B-it-NPU` are different packages: chat only, recipe `ryzenai-llm`, 15 GB and 21 GB. They cannot see the crop.

Load one model. If the first real crop fails, pull a replacement and set `LEMONADE_MODEL` to the new id.

| What went wrong | Pull | Size |
| --- | --- | --- |
| Gemma is slow, or the download is not finished | `MiniCPM-V-4.6-GGUF` | 1.64 GB |
| Gemma says the cup is not a cup | `Qwen3.5-4B-GGUF` | 3.58 GB |

`Qwen3.5-4B-GGUF` is also the model behind QwenJev, so that row is the open vision decision model running through the Lemonade call we already have. Moondream 3 and the Phi-4 ONNX benchmark in RyzenAI-SW are not that call. A 23 GB or 37 GB model does not draw a better box. OpenCV already did.

## Control law

The model does not pick PWM. The box does.

Each cycle:

1. Jetson takes the left camera frame and returns the box.
2. Gemma accepts or rejects the crop.
3. Code maps the box to one short drive pulse, then the watchdog is refreshed:

| Seeing | Command |
| --- | --- |
| not visible | slow spin in place, one direction only |
| left | creep, left side slower |
| right | creep, right side slower |
| center and far | both sides forward, slow |
| center and near, or here | stop both tracks, then `grab()` once |

Clamp every command. One second of motion, then look again. If the model call is slow, the 5-second watchdog stopping the robot is a feature. Gemma only sees the crop, so the call stays small.

## How one run works

The person types one sentence. The model does not drive. Code does.

**The sentence:** `Grab the cup.`

That is the only phrase to rehearse. Voice is the same sentence later, if the typed run already works. Raw `drive` commands stay on the Jetson for Mischa. The judges see the sentence.

**What the laptop does after the sentence:**

1. `GET /look` on robot-drive. The Jetson already cropped the left eye and drew the box.
2. Gemma-4-E2B-it sees only the crop and answers `cup: true` or `cup: false`.
3. Code writes one log line and one motor pulse, then stops the tracks before the next look. Each motor API command lasts 500 ms, so a pulse left running stops on its own.

| JSON | Log line the GUI shows | `POST /drive` body (`seconds` 0.6), then `stop` |
| --- | --- | --- |
| not visible | I do not see the cup. Turning. | `{"left": -0.6, "right": 0.6}` |
| left | The cup is left. Turning left. | `{"left": 0.55, "right": 0.7}` |
| right | The cup is right. Turning right. | `{"left": 0.7, "right": 0.55}` |
| center, far | The cup is ahead. Driving forward. | `{"left": 0.6, "right": 0.6}` |
| center, near or here | The cup is in reach. Stopping. Closing the claw. | `POST /stop`, then `POST /grab` |

Speeds sit just above the `0.5` dead zone. Below that robot-drive sends stop, because a stall can burn a motor. Eight wheels are still two commands: left track, right track. robot-drive re-sends them to the motor API every 0.1 s for the pulse, with `arm` and `gripper` at 0.

Stop the loop after `MAX_LOOKS` (20) looks, or when the claw has closed, or when anyone hits stop. Eight looks of 0.6 s pulses is not enough to turn and cover a meter.

**Where the sentence is typed.** GAIA on the HX 370, one tool named `grab_the_cup` that runs the loop above and prints those log lines. That is the screen. If GAIA is not calling the tool by 15:30, run the same loop from `python grab_cup.py` and type the sentence there. The robot behavior does not change.

**Voice, only after a typed success.** Hold a key, speak “Grab the cup,” Lemonade Whisper writes that text into the same box, then the same loop runs. No spoken reply. The robot moving is the reply. Skip voice if the claw close is not done.

## Demo (60 seconds)

1. Paper cup on the floor, robot about a meter away, cup a little left of center. Empty lane. Someone’s hand on the hardware stop.
2. Say the line. Press start.
3. The laptop shows the live frame, the three JSON fields in big type, and the drive command.
4. The robot creeps, corrects, and stops at the cup.
5. Tracks stop. The claw closes once on the cup.

Rehearse that exact layout twice. Do not invite the judges to rearrange the room unless the first run already worked.

## Build

- On the Jetson: the robot-drive Rust API up, `GET /api/v1/camera/left` returns a JPEG, `GET /look` returns a box from the OpenCV already installed there, `GET /health` on 8081 reports motors ready and a fresh camera frame, `/drive` and `/stop` work, the robot-drive page STOP is on a screen the judges can see. Speed cap at the lowest value that still moves the robot.
- On the HX 370: `lemonade pull Gemma-4-E2B-it-GGUF`. One saved crop returns `{"cup": true}` or `{"cup": false}`.
- Glue: robot-drive on the Jetson, `grab_cup.py` on the laptop. The script calls `http://localhost:13305/api/v1` (if that 404s, it tries `/v1`) and posts speeds to `ROBOT`. GAIA’s `grab_the_cup` wraps that script if the import is quick. The plain script is enough if GAIA fights you after 14:30.
- One page: frame, the three fields, last command, a STOP that calls the motor API's stop.

Fake cups in software are useless. The only test is the real cup on the real floor.

## Clock

- **Until 14:30.** Daemon up. `capture`, `drive 0.6 0.6`, and `stop` work over SSH from the laptop. `Gemma-4-E2B-it-GGUF` returns JSON for one crop of this cup. Mischa writes down the exact claw-close command.
- **14:30–15:30.** `drive_server.py` on the Jetson, `grab_cup.py` on the laptop, real cup. No GAIA and no voice yet.
- **15:30–16:15.** Wrap that script as the GAIA tool `grab_the_cup`. Add the claw close. Type `Grab the cup.`
- **16:15.** Freeze. Two rehearsals of that sentence. Voice only if both rehearsals grabbed the cup.
- **16:40.** One person types the sentence, one watches the robot, one holds the stop.

## Cut if it is 15:30 and the robot is not centering

Drop stereo, drop GAIA, drop the grab. Keep one camera, the JSON labels, the code that maps them to `drive`, and the stop button. A robot that reliably creeps to a cup beats a robot that sometimes picks it up.

## Safety

Low speed, short pulses, watchdog left on, no people in the lane, cup only, hardware stop within reach. The first drive command is in an empty patch of floor, before the cup is in the way.
