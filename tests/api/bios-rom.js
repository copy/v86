#!/usr/bin/env node

import url from "node:url";
import fs from "node:fs";

const __dirname = url.fileURLToPath(new URL(".", import.meta.url));

const TEST_RELEASE_BUILD = +process.env.TEST_RELEASE_BUILD;
const { V86 } = await import(TEST_RELEASE_BUILD ? "../../build/libv86.mjs" : "../../src/main.js");

process.on("unhandledRejection", exn => { throw exn; });

const BIOS_PATH = __dirname + "/../../bios/seabios.bin";
const bios = fs.readFileSync(BIOS_PATH);

// booted from cdrom: the bzimage option rom runs before seabios locks the shadow ram
const config = {
    cdrom: { url: __dirname + "/../../images/linux4.iso", async: true },
    autostart: true,
    memory_size: 64 * 1024 * 1024,
    log_level: 0,
    disable_jit: +process.env.DISABLE_JIT,
};

// the markers are split in the commands, so that the echoed command line doesn't match

// each command writes the inverted value, reads it back and restores the original
// 0xC2000, 0xC4000: vga bios (pam1), 0xF2000: system bios (pam0 high nibble)
const pam_commands = [
    `o=$(devmem 0xC2000 8); devmem 0xC2000 8 $(( o ^ 0xFF )); n=$(devmem 0xC2000 8); devmem 0xC2000 8 $o; echo "pam""-result 0xC2000 8 $o $n"\n`,
    `o=$(devmem 0xC2000 16); devmem 0xC2000 16 $(( o ^ 0xFFFF )); n=$(devmem 0xC2000 16); devmem 0xC2000 16 $o; echo "pam""-result 0xC2000 16 $o $n"\n`,
    `o=$(devmem 0xC2000 32); devmem 0xC2000 32 $(( o ^ 0xFFFFFFFF )); n=$(devmem 0xC2000 32); devmem 0xC2000 32 $o; echo "pam""-result 0xC2000 32 $o $n"\n`,
    `o=$(devmem 0xC4000 8); devmem 0xC4000 8 $(( o ^ 0xFF )); n=$(devmem 0xC4000 8); devmem 0xC4000 8 $o; echo "pam""-result 0xC4000 8 $o $n"\n`,
    `o=$(devmem 0xC4000 16); devmem 0xC4000 16 $(( o ^ 0xFFFF )); n=$(devmem 0xC4000 16); devmem 0xC4000 16 $o; echo "pam""-result 0xC4000 16 $o $n"\n`,
    `o=$(devmem 0xC4000 32); devmem 0xC4000 32 $(( o ^ 0xFFFFFFFF )); n=$(devmem 0xC4000 32); devmem 0xC4000 32 $o; echo "pam""-result 0xC4000 32 $o $n"\n`,
    `o=$(devmem 0xF2000 8); devmem 0xF2000 8 $(( o ^ 0xFF )); n=$(devmem 0xF2000 8); devmem 0xF2000 8 $o; echo "pam""-result 0xF2000 8 $o $n"\n`,
    `o=$(devmem 0xF2000 16); devmem 0xF2000 16 $(( o ^ 0xFFFF )); n=$(devmem 0xF2000 16); devmem 0xF2000 16 $o; echo "pam""-result 0xF2000 16 $o $n"\n`,
    `o=$(devmem 0xF2000 32); devmem 0xF2000 32 $(( o ^ 0xFFFFFFFF )); n=$(devmem 0xF2000 32); devmem 0xF2000 32 $o; echo "pam""-result 0xF2000 32 $o $n"\n`,
];

// busybox's devmem can't map the last page of the address space
const flash_read_commands = [
    `echo "rom""-read 0xFFFFE000 $(devmem 0xFFFFE000 32)"\n`,
    `echo "rom""-read 0xFFFFEFFC $(devmem 0xFFFFEFFC 32)"\n`,
    `echo "rom""-read 0xFFFF0000 $(devmem 0xFFFF0000 32)"\n`,
    `echo "rom""-read 0xFFFE8000 $(devmem 0xFFFE8000 32)"\n`,
    `echo "rom""-read 0xFFF00000 $(devmem 0xFFF00000 32)"\n`,
];
const flash_write_commands = [
    `devmem 0xFFFFE000 32 0x12345678; echo "rom""-read 0xFFFFE000 $(devmem 0xFFFFE000 32)"\n`,
];

const done_command = `echo "test""-done"\n`;

const timeout = setTimeout(() => {
    console.error("timeout");
    process.exit(1);
}, 180 * 1000);

let failures = 0;

function expected_flash_dword(addr)
{
    const offset = addr - (0x100000000 - bios.length);
    if(offset < 0)
    {
        return 0xFFFFFFFF;
    }
    return bios.readUInt32LE(offset);
}

function handle_line(line)
{
    const parts = line.split(" ");

    if(parts[0] === "pam-result")
    {
        const [, addr, width, before, after] = parts;
        const ok = before === after;
        if(!ok) failures++;
        console.log("%s: %s-bit write to %s: before=%s after=%s", ok ? "ok" : "fail", width, addr, before, after);
    }
    else if(parts[0] === "rom-read")
    {
        const [, addr, value] = parts;
        const expected = expected_flash_dword(parseInt(addr, 16));
        const ok = (parseInt(value, 16) >>> 0) === expected;
        if(!ok) failures++;
        console.log("%s: flash read at %s: got %s expected 0x%s",
            ok ? "ok" : "fail", addr, value, expected.toString(16).toUpperCase());
    }
}

function run_commands(emulator, commands)
{
    return new Promise(resolve => {
        let line = "";
        const listener = function(byte)
        {
            const chr = String.fromCharCode(byte);
            if(chr !== "\n")
            {
                if(chr >= " " && chr <= "~") line += chr;
                return;
            }
            if(line === "test-done")
            {
                emulator.remove_listener("serial0-output-byte", listener);
                resolve();
            }
            handle_line(line);
            line = "";
        };
        emulator.add_listener("serial0-output-byte", listener);
        for(const command of commands) emulator.serial0_send(command);
    });
}

const emulator = new V86({
    ...config,
    bios: { url: BIOS_PATH },
    vga_bios: { url: __dirname + "/../../bios/vgabios.bin" },
});

await new Promise(resolve => {
    let line = "";
    const listener = function(byte)
    {
        const chr = String.fromCharCode(byte);
        line = chr === "\n" ? "" : line + chr;
        if(line.endsWith("~% "))
        {
            emulator.remove_listener("serial0-output-byte", listener);
            resolve();
        }
    };
    emulator.add_listener("serial0-output-byte", listener);
});

console.log("booted, running devmem");
await run_commands(emulator, [...pam_commands, ...flash_read_commands, ...flash_write_commands, done_command]);

const state = await emulator.save_state();
await emulator.destroy();

console.log("restoring state without bios");
const restored = new V86({
    ...config,
    initial_state: { buffer: state },
});
await new Promise(resolve => restored.add_listener("emulator-loaded", resolve));
await run_commands(restored, [...flash_read_commands, done_command]);
await restored.destroy();

clearTimeout(timeout);

if(failures)
{
    console.error("%d checks failed", failures);
    process.exit(1);
}
console.log("ok");
