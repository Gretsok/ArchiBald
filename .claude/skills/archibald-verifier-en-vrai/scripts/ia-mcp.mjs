// Joue le rôle d'une IA branchée sur archibald-mcp (JSON-RPC sur stdio), sans client MCP.
//
// Usage : node ia-mcp.mjs <archibald-mcp.exe> <projet.archibald | postgres://…> [--allow-apply] [--lang en]
// Une seule de ces variables :
//   SCHEMA=commit_changes   affiche le schéma d'entrée d'un outil (format exact des opérations)
//   CALLS='[["get_overview",{}],["search",{"query":"Commandes"}]]'   appels successifs
//   OPS='[{"op":"create_system",…}]'   transaction complète : begin, commit_changes, get_diff,
//                                       submit (TITLE et MESSAGE facultatifs)
// MAX=1500 : longueur affichée de chaque réponse. Code de sortie 1 si un appel a échoué.
import { spawn } from 'node:child_process';
import readline from 'node:readline';

const [, , exe, project, ...options] = process.argv;
if (!exe || !project) {
  console.error('usage : node ia-mcp.mjs <archibald-mcp> <projet> [options du serveur]');
  process.exit(2);
}
const server = spawn(exe, [project, ...options], { stdio: ['pipe', 'pipe', 'inherit'] });
const pending = new Map();
let next = 0;
readline.createInterface({ input: server.stdout }).on('line', (line) => {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    console.log(`(hors protocole) ${line}`);
    return;
  }
  pending.get(message.id)?.(message);
});
const rpc = (method, params) =>
  new Promise((resolve) => {
    const id = ++next;
    pending.set(id, resolve);
    server.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
  });

const max = Number(process.env.MAX ?? 1500);
let failed = false;
async function call(name, args = {}) {
  const reply = await rpc('tools/call', { name, arguments: args });
  const text =
    reply.result?.content?.map((c) => c.text ?? '').join('\n') ?? JSON.stringify(reply.error);
  const error = Boolean(reply.error || reply.result?.isError);
  failed ||= error;
  const shown = text.length > max ? `${text.slice(0, max)}\n…` : text;
  console.log(`\n== ${name}${error ? ' — ERREUR' : ''}\n${shown}`);
  return text;
}

await rpc('initialize', {
  protocolVersion: '2025-06-18',
  capabilities: {},
  clientInfo: { name: 'essai ArchiBald', version: '1' },
});
server.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);
const tools = (await rpc('tools/list', {})).result.tools;
console.log(`outils : ${tools.map((t) => t.name).join(', ')}`);

if (process.env.SCHEMA) {
  const tool = tools.find((t) => t.name === process.env.SCHEMA);
  console.log(tool ? JSON.stringify(tool.inputSchema, null, 1) : `outil inconnu : ${process.env.SCHEMA}`);
} else if (process.env.CALLS) {
  for (const [name, args] of JSON.parse(process.env.CALLS)) await call(name, args);
} else if (process.env.OPS) {
  await call('begin_transaction', { title: process.env.TITLE ?? 'Essai' });
  await call('commit_changes', {
    message: process.env.MESSAGE ?? 'Essai',
    operations: JSON.parse(process.env.OPS),
  });
  await call('get_diff');
  await call('submit_transaction');
}
server.stdin.end();
process.exitCode = failed ? 1 : 0;
