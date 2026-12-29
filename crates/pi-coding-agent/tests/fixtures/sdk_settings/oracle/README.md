# Regenerate the SettingsManager fixture

Use a clean checkout of [earendil-works/pi](https://github.com/earendil-works/pi) at `35dfa757378bd7a8570670e99c2687bdd1039a06`. Run `npm ci --ignore-scripts` in that checkout. The original fixture used Node v22.23.3 on macOS.

From the `sdk_settings` directory, set `upstream` to the checkout path. Set `PI_NODE_PATH` if the required Node executable isn't on `PATH`.

```sh
upstream=/path/to/pi
run="$(mktemp -d)/settings"
python3 -I oracle/prepare_run.py prepare "$run" "$upstream"
```

The script checks the Git revision and file hashes, then copies only the source and package files listed in the manifests. It writes two commands to `run-inputs.json`, each with a separate home and working directory. Run them with their recorded environments:

```sh
python3 -I - "$run/run-inputs.json" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

for command in json.loads(Path(sys.argv[1]).read_text())["commands"]:
    subprocess.run(command["argv"], cwd=command["cwd"], env=command["env"],
                   check=True, timeout=command["timeoutSeconds"])
PY
python3 -I oracle/prepare_run.py verify "$run" "$upstream"
```

The loader resolves the workspace import `@earendil-works/pi-ai/utils/retry` to the pinned TypeScript source because the built JavaScript isn't in Git. Verification checks the loaded modules, the unchanged run copy, coverage and identical output from both runs.

Compare `$run/out-1/golden.json` with the checked-in fixture before updating it. Only the compact JSON and expected hashes belong in the repository. Keep the run directory local.
