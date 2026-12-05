import { createHash } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import type { Duplex } from "node:stream";

export const E2E_READY = "/__e2e/voice";
export const VOICE_TICKET = "tk-socket";
export const VOICE_PREVIEW = { committed: "why is", tentative: " see eye" };
export const VOICE_HEARD = "why is see eye red";

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

function frame(opcode: number, payload: Buffer): Buffer {
  const n = payload.length;
  const head = n < 126 ? Buffer.from([0x80 | opcode, n]) : Buffer.from([0x80 | opcode, 126, n >> 8, n & 0xff]);
  return Buffer.concat([head, payload]);
}

const sendJson = (socket: Duplex, value: unknown) => socket.write(frame(1, Buffer.from(JSON.stringify(value))));

function session(socket: Duplex) {
  let buf = Buffer.alloc(0);
  let frames = 0;
  const onMessage = (opcode: number, data: Buffer) => {
    if (opcode === 8) {
      socket.end(frame(8, Buffer.alloc(0)));
      return;
    }
    if (opcode === 2) {
      if (!data.length || data.length % 4) return sendJson(socket, { type: "error", message: `bad PCM frame of ${data.length} bytes` });
      frames++;
      return sendJson(socket, { type: "update", text: VOICE_PREVIEW });
    }
    if (opcode !== 1) return;
    const msg = JSON.parse(data.toString("utf8")) as { type?: string };
    if (msg.type === "start") sendJson(socket, { type: "ready" });
    if (msg.type === "finish") sendJson(socket, frames ? { type: "finished", text: VOICE_HEARD } : { type: "error", message: "no audio arrived" });
  };
  socket.on("data", (chunk: Buffer) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      if (buf.length < 2) return;
      const opcode = buf.readUInt8(0) & 0x0f;
      let len = buf.readUInt8(1) & 0x7f;
      let at = 2;
      if (len === 126) {
        if (buf.length < 4) return;
        len = buf.readUInt16BE(2);
        at = 4;
      } else if (len === 127) {
        if (buf.length < 10) return;
        len = Number(buf.readBigUInt64BE(2));
        at = 10;
      }
      if (buf.length < at + 4 + len) return;
      const mask = buf.subarray(at, at + 4);
      const data = Buffer.from(buf.subarray(at + 4, at + 4 + len));
      for (let i = 0; i < data.length; i++) data.writeUInt8(data.readUInt8(i) ^ mask.readUInt8(i % 4), i);
      buf = buf.subarray(at + 4 + len);
      onMessage(opcode, data);
    }
  });
  socket.on("error", () => socket.destroy());
}

export function serveVoiceSocket(server: Server | null | undefined): void {
  server?.on("upgrade", (req: IncomingMessage, socket: Duplex) => {
    const url = new URL(req.url ?? "/", "http://localhost");
    if (url.pathname !== "/api/voice/stream") return;
    const key = req.headers["sec-websocket-key"];
    if (url.searchParams.get("ticket") !== VOICE_TICKET || typeof key !== "string") {
      socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
      return;
    }
    const accept = createHash("sha1").update(key + GUID).digest("base64");
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    session(socket);
  });
}
