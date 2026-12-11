#!/usr/bin/env python3
"""Type "Grab the cup." Confirm the crop from the robot, then pulse the tracks.

Runs on the HX 370. robot-drive on the Jetson owns the cameras, the OpenCV box, and the motors.
"""

import base64
import json
import os
import sys
import urllib.error
import urllib.request

ROBOT = os.environ.get("ROBOT", "http://jetson:8081").rstrip("/")
LEMONADE = os.environ.get("LEMONADE", "http://127.0.0.1:13305/api/v1").rstrip("/")
MODEL = os.environ.get("LEMONADE_MODEL", "Gemma-4-E2B-it-GGUF")
MAX_LOOKS = int(os.environ.get("MAX_LOOKS", "20"))

LEFT_X = float(os.environ.get("LEFT_X", "0.40"))
RIGHT_X = float(os.environ.get("RIGHT_X", "0.60"))
NEAR_H = float(os.environ.get("NEAR_H", "0.28"))
NEAR_BOTTOM = float(os.environ.get("NEAR_BOTTOM", "0.55"))
# A box touching the bottom of the image is a cup under the camera, in front of the claw.
# Its bottom is cut off, so its height shrinks as the robot gets closer: never read it as far.
EDGE_BOTTOM = float(os.environ.get("EDGE_BOTTOM", "0.97"))
# A centered cup this low that disappears on the next look went under the camera: grab it.
VANISH_BOTTOM = float(os.environ.get("VANISH_BOTTOM", "0.85"))
# Seconds per pulse. Spins are shorter so the cup does not slide out of view; the last
# approach pulses are shorter so the claw does not push the cup away.
DRIVE_SECONDS = float(os.environ.get("DRIVE_SECONDS", "0.6"))
SPIN_SECONDS = float(os.environ.get("SPIN_SECONDS", "0.4"))
CLOSE_SECONDS = float(os.environ.get("CLOSE_SECONDS", "0.3"))
CLOSE_H = NEAR_H * float(os.environ.get("CLOSE_FRACTION", "0.7"))

PULSES = {
    "none": ("I do not see the cup. Turning.", -0.6, 0.6),
    "lost_right": ("I lost the cup on the right. Turning right.", 0.6, -0.6),
    "lost_left": ("I lost the cup on the left. Turning left.", -0.6, 0.6),
    "spin_left": ("The cup is close and left. Turning in place.", -0.6, 0.6),
    "spin_right": ("The cup is close and right. Turning in place.", 0.6, -0.6),
    "left": ("The cup is left. Turning left.", 0.55, 0.7),
    "right": ("The cup is right. Turning right.", 0.7, 0.55),
    "forward": ("The cup is ahead. Driving forward.", 0.6, 0.6),
}


def request(method, url, payload=None, timeout=30):
    data = None if payload is None else json.dumps(payload).encode()
    headers = {"Content-Type": "application/json"} if data is not None else {}
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as res:
            return res.read()
    except urllib.error.HTTPError as exc:
        detail = exc.read().decode(errors="replace")[:300]
        raise RuntimeError(f"HTTP {exc.code} {url}: {detail}") from exc


def classify(box, eye_h, eye_w):
    x, y, w, h = box
    center = (x + w / 2) / eye_w
    if center < LEFT_X:
        horizontal = "left"
    elif center > RIGHT_X:
        horizontal = "right"
    else:
        horizontal = "center"
    bottom = y + h
    if bottom >= EDGE_BOTTOM * eye_h:
        distance = "near"  # clipped by the image edge: as close as the camera can see
    elif h / eye_h >= NEAR_H and bottom > NEAR_BOTTOM * eye_h:
        distance = "near"
    else:
        distance = "far"
    return horizontal, distance


def lemonade_bases():
    bases = [LEMONADE]
    if LEMONADE.endswith("/api/v1"):
        bases.append(LEMONADE[: -len("/api/v1")] + "/v1")
    elif LEMONADE.endswith("/v1"):
        bases.append(LEMONADE[: -len("/v1")] + "/api/v1")
    return bases


def lemonade_chat(crop_b64):
    payload = {
        "model": MODEL,
        "temperature": 0,
        "max_tokens": 40,
        "response_format": {"type": "json_object"},
        "messages": [
            {
                "role": "user",
                "content": [
                    {
                        "type": "text",
                        "text": 'Is this a paper cup? Reply with JSON only: {"cup": true} or {"cup": false}.',
                    },
                    {
                        "type": "image_url",
                        "image_url": {"url": f"data:image/jpeg;base64,{crop_b64}"},
                    },
                ],
            }
        ],
    }
    last = None
    for base in lemonade_bases():
        try:
            body = request("POST", base + "/chat/completions", payload, timeout=45)
            return json.loads(body)
        except RuntimeError as exc:
            last = exc
            if "HTTP 404" not in str(exc):
                break
    raise last


def cup_from_response(data):
    content = data["choices"][0]["message"]["content"]
    if isinstance(content, list):
        content = "".join(
            part.get("text", "") for part in content if isinstance(part, dict)
        )
    text = content.strip()
    if "```" in text:
        text = text.split("```", 2)[1]
        if text.lstrip().startswith("json"):
            text = text.lstrip()[4:]
    return bool(json.loads(text.strip())["cup"])


def say(text, **fields):
    """Print the log line and show it on the robot page. The robot page is best effort."""
    print(text, flush=True)
    try:
        request("POST", ROBOT + "/log", {"text": text, **fields}, timeout=5)
    except Exception:
        pass


def pulse(kind, seconds=None, **fields):
    line, left, right = PULSES[kind]
    if seconds is None:
        seconds = SPIN_SECONDS if left * right < 0 else DRIVE_SECONDS
    say(line, **fields)
    request(
        "POST",
        ROBOT + "/drive",
        {"left": left, "right": right, "seconds": seconds},
        timeout=20,
    )


def stop():
    request("POST", ROBOT + "/stop", {}, timeout=10)


def box_ratios(box, eye_h, eye_w):
    x, y, w, h = box
    return (x + w / 2) / eye_w, h / eye_h, (y + h) / eye_h


def report_reach():
    look = json.loads(request("GET", ROBOT + "/look", timeout=20))
    save_frame(look)
    box = look.get("box")
    if not box:
        print(
            "No box. On an empty lane, POST /floor on the Jetson, then put the cup where the claw can reach.",
            flush=True,
        )
        return 1
    center, height_ratio, bottom_ratio = box_ratios(box, look["height"], look["width"])
    near_bottom = max(0.0, bottom_ratio - 0.02)
    print(
        f"center {center:.2f}  height {height_ratio:.2f}  bottom {bottom_ratio:.2f}",
        flush=True,
    )
    print(
        f"When the claw can reach this cup: NEAR_H={height_ratio:.2f} NEAR_BOTTOM={near_bottom:.2f}",
        flush=True,
    )
    return 0


def save_frame(look):
    if look.get("frame"):
        with open("last_eye.jpg", "wb") as f:
            f.write(base64.b64decode(look["frame"]))


def lost_pulse(last_side):
    if last_side == "right":
        pulse("lost_right", cup=False)
    elif last_side == "left":
        pulse("lost_left", cup=False)
    else:
        pulse("none", cup=False)


def grab(**fields):
    stop()
    say("The cup is in reach. Stopping. Closing the claw.", **fields)
    try:
        request("POST", ROBOT + "/grab", {}, timeout=30)
    except Exception as exc:
        say(f"Claw did not close. {exc}", **fields)
        return f"Reached the cup, but the claw did not close: {exc}"
    say("Got the cup.", **fields)
    return "Got the cup."


def run_loop():
    last_side = None  # where the cup was last confirmed, to turn back toward it
    # True when the last confirmed cup was centered and low in the image. If it then
    # vanishes, the forward pulse carried it below the camera, in front of the claw.
    under_claw = False
    for _ in range(MAX_LOOKS):
        look = json.loads(request("GET", ROBOT + "/look", timeout=20))
        save_frame(look)
        box = look.get("box")
        is_cup = False
        if box and look.get("crop"):
            try:
                is_cup = cup_from_response(lemonade_chat(look["crop"]))
            except Exception as exc:
                say(f"Lemonade did not answer. Stopping. {exc}")
                return "Stopped: Lemonade did not answer."
        if not is_cup:
            if under_claw:
                say("The cup went below the camera, in front of the claw.", cup=False)
                return grab(cup=True, horizontal="center", distance="near")
            lost_pulse(last_side)
            continue
        center, height_ratio, bottom_ratio = box_ratios(box, look["height"], look["width"])
        print(
            f"Cup box center {center:.2f}, height {height_ratio:.2f}, bottom {bottom_ratio:.2f}.",
            flush=True,
        )
        horizontal, distance = classify(box, look["height"], look["width"])
        fields = {"cup": True, "horizontal": horizontal, "distance": distance}
        last_side = horizontal if horizontal != "center" else last_side
        under_claw = horizontal == "center" and bottom_ratio >= VANISH_BOTTOM
        if horizontal == "center" and distance == "near":
            return grab(**fields)
        if distance == "near":
            # Close but off center: turn in place, do not creep into the cup.
            pulse("spin_left" if horizontal == "left" else "spin_right", seconds=0.25, **fields)
        elif horizontal == "left":
            pulse("left", **fields)
        elif horizontal == "right":
            pulse("right", **fields)
        else:
            seconds = CLOSE_SECONDS if height_ratio >= CLOSE_H else DRIVE_SECONDS
            pulse("forward", seconds=seconds, **fields)
    say(f"Stopped after {MAX_LOOKS} looks.")
    return f"Stopped after {MAX_LOOKS} looks without reaching the cup."


def grab_the_cup():
    """The whole behavior. The tracks are stopped on every exit, including Ctrl+C."""
    try:
        return run_loop()
    finally:
        try:
            stop()
        except Exception as exc:
            print(f"Could not send stop: {exc}", flush=True)


def main():
    if "--reach" in sys.argv[1:]:
        return report_reach()
    sentence = " ".join(sys.argv[1:]).strip()
    if not sentence:
        sentence = input("Sentence: ").strip()
    if sentence.lower().rstrip(".") != "grab the cup":
        print("Type: Grab the cup.")
        return 1
    try:
        result = grab_the_cup()
    except KeyboardInterrupt:
        print("Stopped by hand.")
        return 130
    except Exception as exc:
        print(f"Stopped: {exc}")
        return 1
    return 0 if result == "Got the cup." else 1


if __name__ == "__main__":
    raise SystemExit(main())
