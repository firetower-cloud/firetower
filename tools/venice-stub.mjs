/**
 * An OpenAI-compatible endpoint that stands in for one nobody has a key for.
 *
 * Venice is the worked example in #652 and there is no Venice key, so this is
 * what the *unpriced custom endpoint* half of pi's connection work is proved
 * against. It is deliberately the smallest thing that is honestly an endpoint:
 * it lists models at `GET /models` the way Venice's own documentation says to
 * read them, and it answers `POST /chat/completions` as a stream.
 *
 * It prices nothing, which is the point — a custom endpoint reports no pricing
 * and a turn on it shows tokens and no money.
 *
 *     node tools/venice-stub.mjs 8942
 *
 * It prints every request it is given, so a demo can show which key reached it
 * and how many times.
 */
import { createServer } from "node:http";

const port = Number(process.argv[2] || 8942);
const MODELS = ["venice-uncensored", "qwen3-4b", "llama-3.3-70b"];

let requests = 0;

createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => {
    requests += 1;
    // The key is reported as its shape, never its value: this prints to a
    // terminal somebody may paste from.
    const auth = req.headers.authorization ?? "";
    const shape = auth ? `${auth.slice(0, 11)}…(${auth.length} chars)` : "none";
    console.log(`#${requests} ${req.method} ${req.url} auth=${shape}`);

    if (req.url.replace(/\?.*$/, "").endsWith("/models")) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ object: "list", data: MODELS.map((id) => ({ id, object: "model", owned_by: "venice" })) }));
      return;
    }

    const asked = JSON.parse(body || "{}");
    const said = asked.messages?.at(-1)?.content ?? "";
    const reply = `Served by the stub at :${port}. You said: ${typeof said === "string" ? said.slice(0, 120) : "[parts]"}`;
    res.writeHead(200, { "content-type": "text/event-stream" });
    const base = { id: `chatcmpl-${requests}`, object: "chat.completion.chunk", created: 1, model: asked.model };
    const frame = (o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
    frame({ ...base, choices: [{ index: 0, delta: { role: "assistant", content: reply }, finish_reason: null }] });
    frame({ ...base, choices: [{ index: 0, delta: {}, finish_reason: "stop" }] });
    frame({ ...base, choices: [], usage: { prompt_tokens: 1234, completion_tokens: 56, total_tokens: 1290 } });
    res.write("data: [DONE]\n\n");
    res.end();
  });
}).listen(port, "127.0.0.1", () => console.log(`stub listening on http://127.0.0.1:${port}/v1`));
