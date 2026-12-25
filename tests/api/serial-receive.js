#!/usr/bin/env node

import url from "node:url";
import assert from "node:assert/strict";
import crypto from "node:crypto";

const __dirname = url.fileURLToPath(new URL(".", import.meta.url));

const TEST_RELEASE_BUILD = +process.env.TEST_RELEASE_BUILD;
const { V86 } = await import(TEST_RELEASE_BUILD ? "../../build/libv86.mjs" : "../../src/main.js");

process.on("unhandledRejection", exn => { throw exn; });

// more than linux reads from a uart during a single interrupt (131584 bytes)
const SIZE = +process.env.SIZE || 300000;

const emulator = new V86({
    bios: { url: __dirname + "/../../bios/seabios.bin" },
    vga_bios: { url: __dirname + "/../../bios/vgabios.bin" },
    bzimage: { url: __dirname + "/../../images/buildroot-bzimage68.bin" },
    cmdline: "console=ttyS0",
    autostart: true,
    memory_size: 64 * 1024 * 1024,
    uart1: true,
    log_level: 0,
    disable_jit: +process.env.DISABLE_JIT,
});

const data = new Uint8Array(SIZE);
for(let i = 0; i < SIZE; i++) data[i] = i * 7 + (i >> 8);
const expected = SIZE + " " + crypto.createHash("md5").update(data).digest("hex");

const timeout = setTimeout(() => {
    console.log(serial_text);
    throw new Error("Timeout");
}, 120 * 1000);

let serial_text = "";
let stage = 0;
let start = 0;

emulator.add_listener("serial0-output-byte", function(byte)
{
    serial_text += String.fromCharCode(byte);

    if(stage === 0 && serial_text.endsWith("~% "))
    {
        stage++;
        emulator.serial0_send("stty -F /dev/ttyS1 raw -echo -ixon -ixoff; cat /dev/ttyS1 > /tmp/r &\n");
        emulator.serial0_send("sleep 1; echo opened=$((1+1))\n");
    }
    else if(stage === 1 && serial_text.endsWith("opened=2\r\n"))
    {
        stage++;
        console.log("Booted, sending %d bytes to ttyS1", SIZE);
        start = Date.now();
        emulator.serial_send_bytes(1, data);
        emulator.serial0_send("while [ $(wc -c < /tmp/r) -lt " + SIZE + " ]; do sleep 0.1; done; echo result=$(wc -c < /tmp/r) $(md5sum < /tmp/r)\n");
    }
    else if(stage === 2 && byte === 10 && /result=\d+ \w+/.test(serial_text))
    {
        stage++;
        console.log("Received after %d ms", Date.now() - start);
        const result = serial_text.match(/result=(\d+ \w+)/)[1];
        assert.equal(result, expected);
        console.log("ok");
        clearTimeout(timeout);
        emulator.destroy();
    }
});
