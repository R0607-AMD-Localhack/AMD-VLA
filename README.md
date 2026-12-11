# AMD-VLA

Run the Rust controller on the AMD notebook. Give it a task in the browser, and it sends the robot's camera image to a local vision model on Lemonade. The model returns a scene observation and one action per frame. The notebook validates the action, sends it to the Jetson, and waits for the robot's reply before taking another look.

## Run on the notebook

1. Start the camera and motor services on the Jetson. Use the existing cup service on port 8081, or expose the Rust server with its cameras enabled on port 8000. Check the corresponding health URL from the notebook. [Robot service setup and hardware checks](https://github.com/R0607-AMD-Localhack/robot-drive#real-robot-test)
2. Start Lemonade on the notebook with a GPU backend compatible with your AMD hardware. For example, with the Lemonade server running, load the vision model using Vulkan. [Lemonade backend guide](https://lemonade-server.ai/docs/guide/configuration/llamacpp/) · [Vision model catalog](https://lemonade-server.ai/docs/models.html)

   ```bash
   lemonade pull Gemma-4-E2B-it-GGUF
   lemonade load Gemma-4-E2B-it-GGUF --llamacpp vulkan
   ```

3. From this checkout, using current stable Rust, replace the example IP with the Jetson's address and run one of these commands.

   ```bash
   # With drive_server.py running on the Jetson
   ROBOT=http://192.168.1.42:8081 cargo run --locked --release

   # With the Rust robot-drive API exposed directly
   ROBOT=http://192.168.1.42:8000/api/v1 cargo run --locked --release
   ```

4. Open [the notebook dashboard](http://127.0.0.1:8080), enter a task such as **Grab the cup.**, and select **Start run**. **Stop run** cancels inference or interrupts an active pulse. Closing the tab leaves the controller running.

The camera and decision panels show the exact frame sent to the model, its visible observation, and the command exchange. Use the frame selector to inspect an earlier step. The timeline includes model output, command payloads, acknowledgements, failures, and the final stop. Frames and events stay available until the next run or process exit. To keep the timestamped event log across runs, append stdout to a file, for example `cargo run --locked --release >> runs.jsonl`. The dashboard follows the camera and event views in [agentic-robot](https://github.com/mischa-robots/agentic-robot).

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `ROBOT` | `http://jetson:8081` | Jetson service URL. A base ending in `/api/v1` selects the direct four-motor API. |
| `LEMONADE` | `http://127.0.0.1:13305/api/v1` | Local OpenAI-compatible API base. The controller also tries the alternate `/v1` or `/api/v1` path on a 404. |
| `LEMONADE_MODEL` | `Gemma-4-E2B-it-GGUF` | Installed model with image input and JSON output. |
| `MAX_LOOKS` | `8` | Maximum decisions per run, from 1 to 64. |
| `BIND` | `127.0.0.1:8080` | Dashboard listen address. Anyone who can reach this port can operate the robot. |

The allowed actions are drive, open, grab, and stop. A drive pulse lasts at most 0.6 seconds with each track at zero or signed power of magnitude 0.5–0.8. The 8081 service manages pulse timing and gripper settings. In direct mode the notebook reads the left camera, renews all four motor targets approximately every 100 ms, and explicitly stops each pulse. Direct gripper pulses use power ±0.6 for 1.2 seconds. A grab acknowledgement ends the run. The gripper has no grasp sensor, so the acknowledgement only confirms the motor command. The controller also attempts a stop on model or network errors, the step limit, operator cancellation, and graceful shutdown.

## Verify without hardware

```bash
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The HTTP integration tests launch the controller with local robot and model fixtures. For a test with the real local model and simulated motors, run robot-drive with its GStreamer test camera on the notebook and point `ROBOT` to `http://127.0.0.1:8000/api/v1`. [Robot-drive simulator](https://github.com/R0607-AMD-Localhack/robot-drive#camera-snapshots)

## Original Python cup demo

Autonomous robot control VLA running on AMD Hardware

Toolchain is

VLM (or VLA) on Lemonade with GUI over Gaia

Source: https://rocm.blogs.amd.com/ecosystems-and-partners/rai-lemonade-agents/README.html

The rehearsed sentence is `Grab the cup.` This process crops the robot’s left eye, finds one box, asks Gemma-4-E2B-it on Lemonade whether that crop is a paper cup, and sends a short track pulse to [robot-drive](https://github.com/R0607-AMD-Localhack/robot-drive).

The model does not choose a wheel speed. OpenCV does the box. Gemma only answers `{"cup": true}` or `{"cup": false}`.

```bash
pip install -r requirements.txt
ROBOT=http://192.168.x.x:8081 python3 grab_cup.py "Grab the cup."
```

`ROBOT` defaults to `http://jetson:8081`. `LEMONADE` defaults to `http://127.0.0.1:13305/api/v1` (the script tries `/v1` if that 404s). `LEMONADE_MODEL` defaults to `Gemma-4-E2B-it-GGUF`. Each look writes `last_eye.jpg` with the box drawn on it. The loop stops after 8 looks, after the claw closes, or when Lemonade does not answer.

GAIA tool, once the typed run already grabs the cup:

```python
from gaia import tool
import grab_cup

@tool
def grab_the_cup() -> str:
    grab_cup.grab_the_cup()
    return "done"
```
