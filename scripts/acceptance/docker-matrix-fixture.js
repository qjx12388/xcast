const http = require('http');
const methods = ['sql_query', 'http_fetch', 'ai_ask', 'apple_script', 'oauth_authorize'];
let received = [];
const hostCalls = methods.map((method, i) => ({seq: i + 1, message: {type: 'host_call', method, call_id: method, payload: {}}}));
http.createServer((req, res) => {
  let body = '';
  req.on('data', chunk => body += chunk);
  req.on('end', () => {
    if (req.headers.authorization !== `Bearer ${process.env.XCAST_RUNTIME_TOKEN}`) { res.writeHead(401).end(); return; }
    res.setHeader('content-type', 'application/json');
    if (req.url === '/v1/extensions') return res.end(JSON.stringify({extensions: [{id:'matrix', title:'Matrix', commands:[{name:'matrix', title:'Matrix', mode:'view'}], permissions:[]}]}));
    if (req.url === '/v1/sessions' && req.method === 'POST') { received = []; return res.end('{"id":"matrix"}'); }
    if (req.url === '/v1/sessions/matrix/messages' && req.method === 'POST') {
      received.push(JSON.parse(body));
      console.log(JSON.stringify(received[received.length - 1]));
      return res.end('{}');
    }
    if (req.url.startsWith('/v1/sessions/matrix/events')) {
      const after = Number(new URL(req.url, 'http://localhost').searchParams.get('after'));
      return res.end(JSON.stringify({events: hostCalls.filter(e => e.seq > after), closed: received.length >= 12}));
    }
    if (req.method === 'DELETE') return res.end('{}');
    res.writeHead(404).end('{}');
  });
}).listen(8790, '0.0.0.0');
