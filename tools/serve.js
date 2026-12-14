#!/usr/bin/env bun
/* global Bun */

import path from "node:path";

const PORT = parseInt(process.env.PORT || "8000", 10);
const ROOT = path.resolve(process.argv[2] || ".");

Bun.serve({
    port: PORT,
    async fetch(req)
    {
        if(req.method !== "GET" && req.method !== "HEAD")
        {
            return new Response("Method Not Allowed", { status: 405 });
        }

        const url = new URL(req.url);
        let rel_path = decodeURIComponent(url.pathname);
        if(rel_path.endsWith("/"))
        {
            rel_path += "index.html";
        }

        const file_path = path.resolve(ROOT, "." + rel_path);
        if(file_path !== ROOT && !file_path.startsWith(ROOT + path.sep))
        {
            return new Response("Forbidden", { status: 403 });
        }

        const file = Bun.file(file_path);
        if(!await file.exists())
        {
            return new Response("Not Found", { status: 404 });
        }

        const size = file.size;
        const base_headers = {
            "Accept-Ranges": "bytes",
            "Content-Type": file.type || "application/octet-stream",
        };

        const range = req.headers.get("range");
        if(range && range.startsWith("bytes="))
        {
            const [start_str, end_str] = range.slice(6).split("-", 2);
            const start = start_str ? parseInt(start_str, 10) : 0;
            const end = end_str ? Math.min(parseInt(end_str, 10), size - 1) : size - 1;

            if(Number.isNaN(start) || Number.isNaN(end) || start > end || start < 0 || start >= size)
            {
                return new Response("Range Not Satisfiable", {
                    status: 416,
                    headers: { "Content-Range": `bytes */${size}` },
                });
            }

            const headers = {
                ...base_headers,
                "Content-Range": `bytes ${start}-${end}/${size}`,
                "Content-Length": String(end - start + 1),
            };
            return new Response(req.method === "HEAD" ? null : file.slice(start, end + 1), {
                status: 206,
                headers,
            });
        }

        const headers = {
            ...base_headers,
            "Content-Length": String(size),
        };
        return new Response(req.method === "HEAD" ? null : file, {
            status: 200,
            headers,
        });
    },
});

console.log(`Serving ${ROOT}`);
console.log(`  Release: http://localhost:${PORT}/`);
console.log(`  Debug:   http://localhost:${PORT}/debug.html`);
