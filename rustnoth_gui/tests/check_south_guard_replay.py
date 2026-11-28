"""Exercise failure diagnostics using copies of the two real victory archives."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


def changed(path, transform):
    original = path.read_text(encoding="utf-8")
    result = transform(original)
    if result == original:
        raise AssertionError(f"No change to {path.name}")
    path.write_text(result, encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("checker", "banner", "westin", "native"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    first = args.native / "01_Born_to_the_Banner"
    second = args.native / "02_Proven_by_the_Sword"
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)

        def rejected(name, archive, stage, *messages):
            run = subprocess.run([args.checker, "verify", archive, stage, root / f"{name}.tsv"],
                                 capture_output=True, text=True, encoding="utf-8")
            output = run.stdout + run.stderr
            offsets = [output.find(message) for message in messages]
            if run.returncode == 0 or min(offsets) < 0 or offsets != sorted(offsets):
                raise AssertionError(f"{name}: {output}")
            print(f"{name} rejected: {', '.join(messages)}")

        for name, source, stage, file, transform, message in [
            ("truncated", args.banner, first, "replay.cfg",
             lambda s: re.sub(r'\[step\]\s*kind="dismiss_dialogue"\s*\[/step\]\s*$', '', s), "final dialogue"),
            ("treasury", args.banner, first, "scenario.cfg",
             lambda s: s.replace('carryover_percentage="40"', 'carryover_percentage="39"'), "desktop first-scenario settlement"),
            ("veteran", args.westin, second, "starting-roster.cfg",
             lambda s: s.replace('id="Moreth"', 'id="Another Guard"'), "desktop transfer veterans"),
        ]:
            archive = root / f"{name}.rnsave"
            shutil.copytree(source, archive)
            changed(archive / file, transform)
            rejected(name, archive, stage, message)

        stage = root / first.name
        stage.mkdir()
        shutil.copyfile(first / "native.stdout", stage / "native.stdout")
        changed(stage / "native.stdout", lambda s: re.sub(r'(?m)^gold\t1\t(\d+)$',
                lambda m: f"gold\t1\t{int(m[1]) + 1}", s, count=1))
        actions = (first / "actions.tsv").read_text(encoding="utf-8").splitlines()
        if not actions[-1].startswith("attack\t"):
            raise AssertionError("Expected the Banner victory attack")
        (stage / "actions.tsv").write_text("\n".join([*actions[:-1], "end_turn"]) + "\n", encoding="utf-8")
        rejected("first divergence", args.banner, stage, "step 0 differs", f"step {len(actions)}: original EndTurn")


if __name__ == "__main__":
    main()
