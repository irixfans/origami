"""Read pages of a commit's combined status and print the checks that passed as a step output."""
import json
import sys


def passed(text):
    decoder, names, at = json.JSONDecoder(), [], 0
    while at < len(text):
        page, at = decoder.raw_decode(text, at)
        names += [s["context"] for s in page["statuses"] or [] if s["status"] == "success"]
        while at < len(text) and text[at].isspace():
            at += 1
    return names


if __name__ == "__main__":
    print("checks=" + json.dumps(passed(sys.stdin.read())))
