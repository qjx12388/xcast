// Test-only local proxy. stdin: {"online":false} / {"online":true}; stdout: JSON events.
import http from 'node:http';
import { createInterface } from 'node:readline';

const target = new URL(process.argv[2]);
if (target.protocol !== 'http:' || target.hostname !== '127.0.0.1') throw new Error('target must be a loopback HTTP origin');
let online = true;
const emit = event => process.stdout.write(`${JSON.stringify(event)}\n`);
createInterface({ input: process.stdin }).on('line', line => {
  try { const command = JSON.parse(line); if (typeof command.online === 'boolean') { online = command.online; emit({ type: 'connection', online }); } } catch { /* ignore malformed control input */ }
});
const server = http.createServer((req, res) => {
  if (!online) { res.writeHead(503, { connection: 'close' }); return res.end(); }
  const upstream = http.request({ hostname: target.hostname, port: target.port, path: req.url, method: req.method, headers: req.headers }, response => {
    res.writeHead(response.statusCode, response.headers);
    const creating = req.method === 'POST' && req.url === '/v1/sessions' && response.statusCode === 201;
    let output = '';
    response.on('data', chunk => { if (creating && output.length < 4096) output += chunk; });
    response.on('end', () => {
      if (creating) {
        try { const { id } = JSON.parse(output); if (typeof id === 'string') emit({ type: 'create', id, status: response.statusCode }); } catch { /* malformed upstream response */ }
      }
      if (req.method === 'DELETE' && /^\/v1\/sessions\/[0-9a-f-]{36}$/.test(req.url)) emit({ type: 'delete', id: req.url.split('/').pop(), status: response.statusCode });
    });
    response.pipe(res);
  });
  upstream.on('error', () => { if (!res.headersSent) res.writeHead(502); res.end(); });
  req.pipe(upstream);
});
server.listen(0, '127.0.0.1', () => emit({ type: 'listening', port: server.address().port }));
