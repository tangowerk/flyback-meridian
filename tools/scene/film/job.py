"""Reads a job that tools/shaders/shim.c has recorded of Mesa's v3d driver, for make.py."""
import struct

# What Mesa puts in for the size of the picture and the range of depths of draw.c: width and height / 2 in 1/256 pixels (upwards in memory
# is downwards on the screen), scale and offset of the depth. They get numbers behind those of the shader itself.
SCREEN = [360 * 256.0, 288 * 256.0, 0.375, 0.625]
# Bytes of the packets that Mesa writes before a draw (src/broadcom/cle/v3d_packet.xml in Mesa, version 4.2).
LENGTHS = {4: 1, 6: 1, 19: 1, 32: 10, 44: 9, 64: 5, 71: 2, 74: 2, 83: 2, 84: 5, 86: 9, 87: 5, 88: 1, 89: 5, 91: 5, 92: 5, 96: 4, 97: 1, 98: 5, 99: 1, 100: 5,
           104: 5, 105: 5, 107: 9, 108: 9, 109: 9, 110: 9, 111: 9, 119: 2, 120: 9,
           34: 14, 36: 10, 38: 14, 43: 9, 106: 9}


def look(buffers, address, size):
    start = max(a for a in buffers if a <= address)
    return buffers[start][address - start:address - start + size]


def programs(name, registers, buffers):
    """What the shader state of the draw refers to: (flat, cache, record, [(code, uniforms)])."""
    at, end, flat, cache, state = registers[0], registers[1], 0, None, None
    while at < end:
        code = look(buffers, at, 1)[0]
        packet = look(buffers, at, LENGTHS[code])
        if code == 98:
            assert packet[1] == 0x40, "only the first 24 varyings, the others smooth"
            flat = int.from_bytes(packet[2:5], "little")
        if code == 71:
            cache = packet[1]
        if code == 64:
            state = struct.unpack_from("<I", packet, 1)[0]
        at += LENGTHS[code]
    assert at == end and code == 4, "ends with a flush"
    attributes, state = state & 31, state & ~31
    head = bytearray(look(buffers, state, 36))
    parts, where_code = [], []
    for where in (12, 20, 28):  # fragment, vertex, coordinate shader
        code_at, uniforms_at = struct.unpack_from("<2I", head, where)
        where_code.append(code_at & ~7)
        code = look(buffers, code_at & ~7, 65536)
        struct.pack_into("<2I", head, where, code_at & 7, 0)
        parts.append((code, uniforms_at))
    struct.pack_into("<I", head, 8, 0)
    # Their addresses count from the first one's.
    records = bytearray(look(buffers, state + 36, 16 * attributes))
    base = struct.unpack_from("<I", records)[0]
    for i in range(attributes):
        struct.pack_into("<I", records, i * 16, struct.unpack_from("<I", records, i * 16)[0] - base)
    # Uniforms of the three follow each other, and then comes the state, at the next multiple of 32.
    starts = [at for _, at in parts] + [state]
    assert starts == sorted(starts)
    # A program ends where the next one in its buffer begins, or with what is in the buffer.
    def cut(code, at):
        start = max(a for a in buffers if a <= at)
        later = [w - at for w in where_code if at < w < start + len(buffers[start])]
        return code[:min(later)] if later else code.rstrip(b"\0")

    parts = [(cut(code, where), at) for (code, at), where in zip(parts, where_code)]
    found = [(code, look(buffers, a, b - a)) for (code, a), b in zip(parts, starts[1:])]
    return flat, cache, bytes(head), bytes(records), found
