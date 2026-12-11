# AMD-VLA

Autonomous robot control VLA running on AMD Hardware

Toolchain is

VLM (or VLA) on Lemonade with GUI over Gaia

Source: https://rocm.blogs.amd.com/ecosystems-and-partners/rai-lemonade-agents/README.html

The rehearsed sentence is `Grab the cup.` The robot already runs OpenCV: it crops the left eye and returns one box. This process asks Gemma-4-E2B-it on Lemonade whether that crop is a paper cup, and sends a short track pulse to [robot-drive](https://github.com/R0607-AMD-Localhack/robot-drive).

The model does not choose a wheel speed. Gemma only answers `{"cup": true}` or `{"cup": false}`.

```bash
ROBOT=http://192.168.x.x:8081 python3 grab_cup.py "Grab the cup."
```

`ROBOT` defaults to `http://jetson:8081`. `LEMONADE` defaults to `http://127.0.0.1:13305/api/v1` (the script tries `/v1` if that 404s). `LEMONADE_MODEL` defaults to `Gemma-4-E2B-it-GGUF`. Each look writes `last_eye.jpg` with the box drawn on it. The loop stops after 8 looks, after the claw closes, or when Lemonade does not answer.

On an empty lane, `POST /floor` on the Jetson saves the floor. With the cup where the claw can reach:

```bash
python3 grab_cup.py --reach
```

That prints `NEAR_H` and `NEAR_BOTTOM`. Export them, along with `LEFT_X` and `RIGHT_X` if the lane needs different side cutoffs, before the grab run. A confirmed cup also prints center, height, and bottom.

GAIA tool, once the typed run already grabs the cup:

```python
from gaia import tool
import grab_cup

@tool
def grab_the_cup() -> str:
    grab_cup.grab_the_cup()
    return "done"
```
