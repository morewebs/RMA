# What the hint on adding servers costs a chat, counted by real tokenizers.
# CI runs it (.github/workflows/ci.yml); docs/prompt-budget.md has the counts.
#   pip install tiktoken==0.14.0 && python scripts/hint-tokens.py
import pathlib
import re
import sys

import tiktoken

LIMIT = 15  # and it has to stay under it

root = pathlib.Path(__file__).resolve().parent.parent
source = root / 'daemon/crates/openremote-daemon/src/ledger/parts.rs'
found = re.findall(r'pub const SERVER_SETUP: &str = "([^"\\\\]+)";', source.read_text(encoding='utf-8'))
if len(found) != 1:
    sys.exit(f'SERVER_SETUP is not one plain string in {source}')

# The blank line between the message and the hint is part of what it costs.
added = '\n\n' + found[0]
over = False
for name in ('cl100k_base', 'o200k_base'):
    count = len(tiktoken.get_encoding(name).encode(added))
    print(f'{name}: {count} tokens')
    over = over or count >= LIMIT
if over:
    sys.exit(f'the hint has to stay under {LIMIT} tokens')
