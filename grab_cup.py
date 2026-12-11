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
MAX_LOOKS = int(os.environ.get("MAX_LOOKS", "8"))

LEFT_X = 0.40
RIGHT_X = 0.60
NEAR_H = 0.28
NEAR_BOTTOM = 0.55

PULSES = {
    "none": ("I do not see the cup. Turning.", -0.6, 0.6),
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
    if h / eye_h >= NEAR_H and bottom > NEAR_BOTTOM * eye_h:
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


def pulse(kind):
    line, left, right = PULSES[kind]
    print(line, flush=True)
    request(
        "POST",
        ROBOT + "/drive",
        {"left": left, "right": right, "seconds": 0.6},
        timeout=20,
    )


def stop():
    request("POST", ROBOT + "/stop", {}, timeout=10)


def grab_the_cup():
    for _ in range(MAX_LOOKS):
        look = json.loads(request("GET", ROBOT + "/look", timeout=20))
        if look.get("frame"):
            open("last_eye.jpg", "wb").write(base64.b64decode(look["frame"]))
        box = look.get("box")
        if not box or not look.get("crop"):
            pulse("none")
            continue
        try:
            is_cup = cup_from_response(lemonade_chat(look["crop"]))
        except Exception as exc:
            print(f"Lemonade did not answer. Stopping. {exc}", flush=True)
            stop()
            return
        if not is_cup:
            pulse("none")
            continue
        horizontal, distance = classify(box, look["height"], look["width"])
        if horizontal == "center" and distance == "near":
            print("The cup is in reach. Stopping. Closing the claw.", flush=True)
            stop()
            try:
                request("POST", ROBOT + "/grab", {}, timeout=20)
            except Exception as exc:
                print(f"Claw did not close. {exc}", flush=True)
            return
        if horizontal == "left":
            pulse("left")
        elif horizontal == "right":
            pulse("right")
        else:
            pulse("forward")
    print("Stopped after 8 looks.", flush=True)
    stop()


def main():
    sentence = " ".join(sys.argv[1:]).strip()
    if not sentence:
        sentence = input("Sentence: ").strip()
    if sentence.lower().rstrip(".") != "grab the cup":
        print("Type: Grab the cup.")
        return 1
    grab_the_cup()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
