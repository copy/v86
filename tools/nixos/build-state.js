#!/usr/bin/env bun

import path from "node:path";
import fs from "node:fs";
import url from "node:url";
import { execFileSync } from "node:child_process";
import { V86 } from "../../build/libv86.mjs";

const __dirname = url.fileURLToPath(new URL(".", import.meta.url));
const V86_ROOT = path.join(__dirname, "../..");
const OUTPUT_FILE = path.join(V86_ROOT, "images/nixos-state.bin");

console.log("Booting NixOS (i686) to capture pre-booted state snapshot...");

const boot_start = Date.now();
let serial_text = "";
let booted = false;
let kbd_verified = false;

const emulator = new V86({
    wasm_path: path.join(V86_ROOT, "build/v86.wasm"),
    bios: { url: path.join(V86_ROOT, "bios/seabios.bin") },
    vga_bios: { url: path.join(V86_ROOT, "bios/vgabios.bin") },
    autostart: true,
    memory_size: 512 * 1024 * 1024,
    vga_memory_size: 8 * 1024 * 1024,
    bzimage_initrd_from_filesystem: true,
    cmdline: [
        "rw apm=off",
        "root=host9p rootfstype=9p rootflags=trans=virtio,version=9p2000.L,cache=loose",
        "mitigations=off audit=0",
        "init_on_free=on",
        "tsc=reliable",
        "random.trust_cpu=on",
        "nowatchdog",
        "console=tty0 console=ttyS0",
        "init=/init",
    ].join(" "),
    filesystem: {
        baseurl: path.join(V86_ROOT, "images/nixos/"),
        basefs: path.join(V86_ROOT, "images/nixos-fs.json"),
    },
    net_device: {
        type: "virtio",
        relay_url: "<UNUSED>",
    },
    screen_dummy: true,
});

emulator.add_listener("serial0-output-byte", function(byte)
{
    const c = String.fromCharCode(byte);
    process.stdout.write(c);
    serial_text += c;

    if(!booted && serial_text.includes("root@nixos:"))
    {
        booted = true;
        console.error("\nBooted in %ds — verifying PS/2 keyboard on tty1...",
            Math.round((Date.now() - boot_start) / 1000));

        // Verify PS/2 keyboard input works on VGA tty1, then drop caches cleanly
        setTimeout(function()
        {
            emulator.keyboard_send_text("dmesg -n 1; sync; echo 3 > /proc/sys/vm/drop_caches; clear; echo TTY1_READY > /dev/ttyS0\n");
        }, 2000);
    }

    if(booted && !kbd_verified && serial_text.includes("TTY1_READY"))
    {
        kbd_verified = true;
        console.error("\nPS/2 keyboard on tty1 verified — saving state...");

        setTimeout(async function()
        {
            const state = await emulator.save_state();
            fs.writeFileSync(OUTPUT_FILE, new Uint8Array(state));
            console.error("Saved raw state to " + OUTPUT_FILE);

            const zst_file = OUTPUT_FILE + ".zst";
            console.error("Compressing to " + zst_file + "...");
            execFileSync("zstd", ["-19", "-f", "--rm", OUTPUT_FILE, "-o", zst_file], { stdio: "inherit" });
            console.error("Done! Created " + zst_file);

            await emulator.destroy();
            process.exit(0);
        }, 3000);
    }
});
