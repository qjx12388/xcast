import sys
from pathlib import Path
source = Path('scripts/acceptance/unit-conversion-macos.py').resolve()
code = source.read_text().replace('\ndef run(*args, **kwargs):', "\nCASES = []\nINVALID_CASES = [x for x in INVALID_CASES if x[0] in ('overflow-cancelled', 'divide-zero', 'shift-decimal-overflow')]\n\ndef run(*args, **kwargs):", 1)
sys.argv = [str(source), 'docs/evidence/2026-11-15-r4-dimensional-grammar/validation/macos/targeted-input']
exec(compile(code, str(source), 'exec'), {'__file__': str(source), '__name__': '__main__'})
