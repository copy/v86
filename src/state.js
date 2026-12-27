import { h, to_uint8array } from "./lib.js";
import { dbg_assert, dbg_log } from "./log.js";
import { CPU } from "./cpu.js";

const STATE_VERSION = 6;
const STATE_MAGIC = 0x86768676|0;
const STATE_INDEX_MAGIC = 0;
const STATE_INDEX_VERSION = 1;
const STATE_INDEX_TOTAL_LEN = 2;
const STATE_INDEX_INFO_LEN = 3;
const STATE_INFO_BLOCK_START = 16;

const ZSTD_MAGIC = 0xFD2FB528;

/** @constructor */
function StateLoadError(msg)
{
    this.message = msg;
}
StateLoadError.prototype = new Error;

const CONSTRUCTOR_TABLE = {
    "Map": Map,
    "Uint8Array": Uint8Array,
    "Int8Array": Int8Array,
    "Uint16Array": Uint16Array,
    "Int16Array": Int16Array,
    "Uint32Array": Uint32Array,
    "Int32Array": Int32Array,
    "Float32Array": Float32Array,
    "Float64Array": Float64Array,
};

function save_object(obj, saved_buffers)
{
    if(typeof obj !== "object" || obj === null)
    {
        dbg_assert(typeof obj !== "function");
        return obj;
    }

    if(Array.isArray(obj))
    {
        return obj.map(x => save_object(x, saved_buffers));
    }

    if(obj instanceof Map)
    {
        return {
            "__state_type__": "Map",
            "args": Array.from(obj.entries()).map(([k, v]) => [
                save_object(k, saved_buffers),
                save_object(v, saved_buffers),
            ]),
        };
    }

    if(obj.constructor === Object)
    {
        console.log(obj);
        dbg_assert(obj.constructor !== Object, "Expected non-object");
    }

    if(obj.BYTES_PER_ELEMENT)
    {
        // Uint8Array, etc.
        var buffer = new Uint8Array(obj.buffer, obj.byteOffset, obj.length * obj.BYTES_PER_ELEMENT);

        const constructor = obj.constructor.name.replace("bound ", "");

        dbg_assert(CONSTRUCTOR_TABLE[constructor]);

        return {
            "__state_type__": constructor,
            "buffer_id": saved_buffers.push(buffer) - 1,
        };
    }

    if(DEBUG && !obj.get_state)
    {
        console.log("Object without get_state: ", obj);
    }

    var state = obj.get_state();
    var result = [];

    for(var i = 0; i < state.length; i++)
    {
        var value = state[i];

        dbg_assert(typeof value !== "function");

        result[i] = save_object(value, saved_buffers);
    }

    return result;
}

function restore_buffers(obj, buffers)
{
    if(typeof obj !== "object" || obj === null)
    {
        dbg_assert(typeof obj !== "function");
        return obj;
    }

    if(Array.isArray(obj))
    {
        for(let i = 0; i < obj.length; i++)
        {
            obj[i] = restore_buffers(obj[i], buffers);
        }

        return obj;
    }

    const type = obj["__state_type__"];
    dbg_assert(type !== undefined);

    const constructor = CONSTRUCTOR_TABLE[type];
    dbg_assert(constructor, "Unkown type: " + type);

    if(obj["args"] !== undefined) {
        return new constructor(obj["args"]);
    }

    const buffer = buffers[obj["buffer_id"]];
    return new constructor(buffer);
}

/* @param {CPU} cpu */
export function save_state(cpu)
{
    var saved_buffers = [];
    var state = save_object(cpu, saved_buffers);

    var buffer_infos = [];
    var total_buffer_size = 0;

    for(var i = 0; i < saved_buffers.length; i++)
    {
        var len = saved_buffers[i].byteLength;

        buffer_infos[i] = {
            offset: total_buffer_size,
            length: len,
        };

        total_buffer_size += len;

        // align
        total_buffer_size = total_buffer_size + 3 & ~3;
    }

    var info_object = JSON.stringify({
        "buffer_infos": buffer_infos,
        "state": state,
    });
    var info_block = new TextEncoder().encode(info_object);

    var buffer_block_start = STATE_INFO_BLOCK_START + info_block.length;
    buffer_block_start = buffer_block_start + 3 & ~3;
    var total_size = buffer_block_start + total_buffer_size;

    //console.log("State: json_size=" + Math.ceil(buffer_block_start / 1024 / 1024) + "MB " +
    //               "buffer_size=" + Math.ceil(total_buffer_size / 1024 / 1024) + "MB");

    var result = new ArrayBuffer(total_size);

    var header_block = new Int32Array(
        result,
        0,
        STATE_INFO_BLOCK_START / 4
    );
    new Uint8Array(result, STATE_INFO_BLOCK_START, info_block.length).set(info_block);
    var buffer_block = new Uint8Array(
        result,
        buffer_block_start
    );

    header_block[STATE_INDEX_MAGIC] = STATE_MAGIC;
    header_block[STATE_INDEX_VERSION] = STATE_VERSION;
    header_block[STATE_INDEX_TOTAL_LEN] = total_size;
    header_block[STATE_INDEX_INFO_LEN] = info_block.length;

    for(var i = 0; i < saved_buffers.length; i++)
    {
        var buffer = saved_buffers[i];
        dbg_assert(buffer.constructor === Uint8Array);
        buffer_block.set(buffer, buffer_infos[i].offset);
    }

    dbg_log("State: json size " + (info_block.byteLength >> 10) + "k");
    dbg_log("State: Total buffers size " + (buffer_block.byteLength >> 10) + "k");

    return result;
}

/* @param {CPU} cpu */
export function restore_state(cpu, state)
{
    state = to_uint8array(state);

    function read_state_header(state, check_length)
    {
        const len = state.length;

        if(len < STATE_INFO_BLOCK_START)
        {
            throw new StateLoadError("Invalid length: " + len);
        }

        // copy, as the state may not be aligned
        const header_block = new Int32Array(state.slice(0, STATE_INFO_BLOCK_START).buffer);

        if(header_block[STATE_INDEX_MAGIC] !== STATE_MAGIC)
        {
            throw new StateLoadError("Invalid header: " + h(header_block[STATE_INDEX_MAGIC] >>> 0));
        }

        if(header_block[STATE_INDEX_VERSION] !== STATE_VERSION)
        {
            throw new StateLoadError(
                    "Version mismatch: dump=" + header_block[STATE_INDEX_VERSION] +
                    " we=" + STATE_VERSION);
        }

        if(check_length && header_block[STATE_INDEX_TOTAL_LEN] !== len)
        {
            throw new StateLoadError(
                    "Length doesn't match header: " +
                    "real=" + len + " header=" + header_block[STATE_INDEX_TOTAL_LEN]);
        }

        return header_block;
    }

    function read_info_block(info_block_buffer)
    {
        const info_block = new TextDecoder().decode(info_block_buffer);
        return JSON.parse(info_block);
    }

    if(state.length >= 4 && new Uint32Array(state.slice(0, 4).buffer)[0] === ZSTD_MAGIC)
    {
        const ctx = cpu.zstd_create_ctx(state.length);
        let state_object;

        // copies the next length bytes of the decompressed state to dest at offset
        const zstd_read_into = (dest, offset, length) =>
        {
            const ptr = cpu.zstd_read(ctx, length) >>> 0;
            if(!ptr)
            {
                throw new StateLoadError("Decompression failed (corrupt or truncated state)");
            }
            dest.set(new Uint8Array(cpu.wasm_memory.buffer, ptr, length), offset);
            cpu.zstd_read_free(ptr, length);
        };
        const zstd_read = length =>
        {
            const result = new Uint8Array(length);
            zstd_read_into(result, 0, length);
            return result;
        };

        try
        {
            new Uint8Array(cpu.wasm_memory.buffer, cpu.zstd_get_src_ptr(ctx) >>> 0, state.length).set(state);

            const header_block = read_state_header(zstd_read(STATE_INFO_BLOCK_START), false);
            const info_block_len = header_block[STATE_INDEX_INFO_LEN];
            const total_len = header_block[STATE_INDEX_TOTAL_LEN];

            if(info_block_len < 0 || STATE_INFO_BLOCK_START + info_block_len > total_len)
            {
                throw new StateLoadError("Invalid info block length: " + info_block_len);
            }

            const info_block_obj = read_info_block(zstd_read(info_block_len));

            state_object = info_block_obj["state"];
            const buffer_infos = info_block_obj["buffer_infos"];
            const buffers = [];

            let position = STATE_INFO_BLOCK_START + info_block_len;

            for(const buffer_info of buffer_infos)
            {
                const front_padding = (position + 3 & ~3) - position;
                const CHUNK_SIZE = 1 * 1024 * 1024;

                if(!(buffer_info.length >= 0 && position + front_padding + buffer_info.length <= total_len))
                {
                    throw new StateLoadError("Invalid buffer: offset=" + buffer_info.offset + " length=" + buffer_info.length);
                }

                zstd_read(front_padding);

                const buffer = new Uint8Array(buffer_info.length);
                buffers.push(buffer.buffer);

                let have = 0;
                while(have < buffer_info.length)
                {
                    const to_read = Math.min(buffer_info.length - have, CHUNK_SIZE);
                    zstd_read_into(buffer, have, to_read);
                    have += to_read;
                }

                position += front_padding + buffer_info.length;
            }

            if((position + 3 & ~3) !== total_len)
            {
                throw new StateLoadError(
                        "Length doesn't match header: " +
                        "real=" + (position + 3 & ~3) + " header=" + total_len);
            }

            state_object = restore_buffers(state_object, buffers);
        }
        finally
        {
            cpu.zstd_free_ctx(ctx);
        }

        cpu.set_state(state_object);
    }
    else
    {
        const info_block_len = read_state_header(state, true)[STATE_INDEX_INFO_LEN];

        if(info_block_len < 0 || STATE_INFO_BLOCK_START + info_block_len > state.length)
        {
            throw new StateLoadError("Invalid info block length: " + info_block_len);
        }

        const info_block_buffer = state.subarray(STATE_INFO_BLOCK_START, STATE_INFO_BLOCK_START + info_block_len);
        const info_block_obj = read_info_block(info_block_buffer);
        let state_object = info_block_obj["state"];
        const buffer_infos = info_block_obj["buffer_infos"];
        let buffer_block_start = STATE_INFO_BLOCK_START + info_block_len;
        buffer_block_start = buffer_block_start + 3 & ~3;

        const buffers = buffer_infos.map(buffer_info => {
            const offset = buffer_block_start + buffer_info.offset;
            if(!(buffer_info.offset >= 0 && buffer_info.length >= 0 && offset + buffer_info.length <= state.length))
            {
                throw new StateLoadError("Invalid buffer: offset=" + buffer_info.offset + " length=" + buffer_info.length);
            }
            return state.slice(offset, offset + buffer_info.length).buffer;
        });

        state_object = restore_buffers(state_object, buffers);
        cpu.set_state(state_object);
    }
}
