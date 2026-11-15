// Local reference probe; requires the installed macOS arm64 Raycast binary.
// Does not load exchange rates or make application fetch requests.
const readline = require('node:readline');
const path = process.env.RAYCAST_CALCULATOR_MODULE || '/Applications/Raycast.app/Contents/Resources/macos-app_RaycastDesktopApp.bundle/Contents/Resources/backend/calculator-rs.darwin-arm64.node';
const { Calculator } = require(path);
const calculator = new Calculator({ locale: process.env.CALCULATOR_LOCALE || 'en-US' });
(async () => {
  for await (const expression of readline.createInterface({ input: process.stdin, crlfDelay: Infinity })) {
    try { console.log(JSON.stringify({ expression, response: JSON.parse(await calculator.calculate(expression)) })); }
    catch (error) { console.log(JSON.stringify({ expression, error: String(error.message || error) })); }
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
