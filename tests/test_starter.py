"""Offline checks for help, presets and protocol fixtures. Python 3.10+."""
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


def read(name):
    return (ROOT / name).read_text(encoding="utf-8")


def load(name):
    return json.loads(read(name))


def leaves(obj, prefix=""):
    for key, value in obj.items():
        if isinstance(value, dict):
            yield from leaves(value, prefix + key + ".")
        else:
            yield prefix + key


class StarterTests(unittest.TestCase):
    def test_bilingual_help(self):
        catalogs = []
        for lang in ("en", "ru"):
            doc = load(f"seed/help.{lang}.json")
            self.assertEqual(doc["locale"], lang)
            self.assertEqual(doc["version"], 1)
            catalogs.append(doc["entries"])
        en, ru = catalogs
        self.assertEqual(en.keys(), ru.keys())
        required = set(leaves(load("seed/defaults.json"))) - {"version"}
        self.assertFalse(required - en.keys(), required - en.keys())
        for key in en:
            with self.subTest(setting=key):
                for entry in (en[key], ru[key]):
                    for field in ("label", "summary", "effect"):
                        self.assertTrue(entry[field].strip())
                    self.assertIn(entry["impact"], ("live", "next", "reload", "restart",
                                                   "preview", "rescan", "engine"))
                self.assertEqual(en[key]["impact"], ru[key]["impact"])
                self.assertEqual(en[key].get("bigmoe_key"), ru[key].get("bigmoe_key"))
                self.assertNotEqual(en[key]["summary"], ru[key]["summary"])

    def test_local_defaults(self):
        settings = load("seed/defaults.json")
        for engine in ("native", "bigmoe"):
            self.assertEqual(settings[engine]["bind"], "127.0.0.1")
        self.assertEqual(settings["agent"]["policy"], "ask_each")
        self.assertIsNone(settings["agent"]["workspace"])
        self.assertEqual(settings["max_loaded"], 1)
        self.assertEqual(settings["locale"], "system")

    def test_budget_examples(self):
        for row in load("fixtures/engine.json")["budget"]:
            plan = max(0, min(row["target_mib"], row["free_mib"]) - row["reserve_mib"])
            self.assertEqual(plan, row["plan_mib"])

    def test_tool_fragments_match_ui_events(self):
        events = [json.loads(line) for line in read("fixtures/events.jsonl").splitlines()]
        self.assertEqual([evt["seq"] for evt in events], list(range(1, len(events) + 1)))
        self.assertEqual(len({evt["run_id"] for evt in events}), 1)
        self.assertEqual(events[-1]["kind"], "run.finished")
        lines = [line[6:] for line in read("fixtures/tool.sse").splitlines() if line.startswith("data: ")]
        self.assertEqual(lines.pop(), "[DONE]")
        choices = [json.loads(line)["choices"][0] for line in lines]
        self.assertEqual(choices[-1]["finish_reason"], "tool_calls")
        parts = [part for item in choices for part in item["delta"].get("tool_calls", [])]
        self.assertGreater(len(parts), 1)
        args = json.loads("".join(p["function"]["arguments"] for p in parts))
        tool = [evt for evt in events if evt["kind"].startswith("tool.")]
        self.assertEqual([e["kind"] for e in tool], ["tool.requested", "tool.decided", "tool.result"])
        self.assertEqual({e["payload"]["call_id"] for e in tool}, {parts[0]["id"]})
        self.assertEqual(args, tool[0]["payload"]["arguments"])
        self.assertEqual(parts[0]["function"]["name"], tool[0]["payload"]["name"])


if __name__ == "__main__":
    unittest.main()
