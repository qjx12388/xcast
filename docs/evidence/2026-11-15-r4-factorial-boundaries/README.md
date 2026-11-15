# Factorial boundary observations

Captured on 2026-11-15 using `../2026-11-15-r4-engine-reference/probe.cjs`
against the installed Raycast calculator native module, with `en-US` locale.
Probe SHA-256: `ef6120f2da6ed67f61bb827aa5f120d4c855926c0c9df99b83bb4b43eac62dd6`;
module SHA-256: `a29e94e2a3ff793b0ce06882cf58b11b5a8b2285b45831ddb5ed5d3228458d11`.
Each `.inputs.txt` lists the expressions in the corresponding JSONL in order;
replay with `node ../2026-11-15-r4-engine-reference/probe.cjs < native.inputs.txt`.
`SHA256SUMS` records both the input manifests and original responses.

The 290 observations sample integer and fractional boundaries, extreme
arguments, arithmetic, and formatting. The 206 gamma inputs comprise 99 values
`n/97` formatted to 12 decimal places for n=1..99, 79 values `n*2.137`
formatted to 8 decimal places for n=1..79, and 28 values
`n.999999999999999` for n=1..28; each has a postfix `!`. Responses include
errors. These samples do not prove correct rounding for every input or platform.
