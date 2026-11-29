import json
import sys
from pathlib import Path

path = Path(sys.argv[1])
data = json.loads(path.read_text())
if isinstance(data, str):
    data = json.loads(data)
path.write_text(json.dumps(data, indent=1) + "\n")
