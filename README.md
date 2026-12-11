# AMD-VLA

Autonomous robot control VLA running on AMD Hardware


Toolchain is

VLM (or VLA) on Lemonade with GUI over Gaia

Source: https://rocm.blogs.amd.com/ecosystems-and-partners/rai-lemonade-agents/README.html

The rehearsed sentence is `Grab the cup.` The robot already runs OpenCV: it takes the left camera image and returns one box. This process asks Gemma-4-E2B-it on Lemonade whether that crop is a paper cup, and sends a short track pulse to [robot-drive](https://github.com/R0607-AMD-Localhack/robot-drive).

The model does not choose a wheel speed. Gemma only answers `{"cup": true}` or `{"cup": false}`.

```bash
ROBOT=http://192.168.x.x:8081 python3 grab_cup.py "Grab the cup."
```

`ROBOT` defaults to `http://jetson:8081`. `LEMONADE` defaults to `http://127.0.0.1:13305/api/v1` (the script tries `/v1` if that 404s). `LEMONADE_MODEL` defaults to `Gemma-4-E2B-it-GGUF`. Each look writes `last_eye.jpg` with the box drawn on it and posts its log line to the robot page (`http://<jetson>:8081/`). The loop stops after `MAX_LOOKS` (20) looks, after the claw closes, when Lemonade does not answer, or on Ctrl+C. The tracks are stopped on every exit.

If the cup drops out of view, the robot turns back toward the side it was last seen on. Near the cup, forward pulses shorten to `CLOSE_SECONDS` (0.3 s), and an off-center cup that is already near is corrected by turning in place, so the claw does not push it away. `DRIVE_SECONDS` (0.6) and `SPIN_SECONDS` (0.4) set the other pulses.

On an empty lane, `POST /floor` on the Jetson saves the floor. With the cup where the claw can reach:

```bash
python3 grab_cup.py --reach
```

That prints `NEAR_H` and `NEAR_BOTTOM`. Export them, along with `LEFT_X` and `RIGHT_X` if the lane needs different side cutoffs, before the grab run. A confirmed cup also prints center, height, and bottom.

A box whose bottom reaches `EDGE_BOTTOM` (0.97) of the image always counts as near. That cup is right in front of the claw, and the image edge cuts it off, so its height shrinks as the robot gets closer. Without this rule the robot reads it as far and pushes the cup away.

If a centered cup whose bottom was at `VANISH_BOTTOM` (0.85) or lower disappears on the next look, the last forward pulse carried it below the camera, in front of the claw. The loop then stops and closes the claw instead of turning to search.

The claw closes through `POST /grab`, which runs the gripper motor through robot-drive's Rust motor API. Check `GET /health` on port 8081 before the grab run. If the motor API is down, the robot stops at the cup and reports that the claw did not close.

GAIA tool, once the typed run already grabs the cup:

```python
from gaia import tool
import grab_cup

@tool
def grab_the_cup() -> str:
    return grab_cup.grab_the_cup()  # "Got the cup." or why it stopped
```
