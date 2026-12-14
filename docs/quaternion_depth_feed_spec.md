# QDF/1: Quaternion Depth Feed specification

Version 1.0 draft, 14 December 2026. An invented market data format for protocol emulation. It belongs to no exchange.

## 1. Scope

QDF/1 carries up to 10 price levels per side for many instruments, one way, from a publisher to a receiver. It is small enough to bit-bang. There is no handshake and no retransmission.

## 2. Physical layer

| Signal | Driver | Idle | Function |
| --- | --- | --- | --- |
| CS | publisher | high | low for exactly one packet |
| SCK | publisher | low | bit clock |
| DATA | publisher | low | serial data |

The three signals share a ground with the receiver. Signalling follows SPI mode 0: DATA changes while SCK is low and is sampled on the rising edge. Bytes are sent most significant bit first.

The nominal SCK rate is 1 MHz. Each SCK high and low phase, CS setup before the first rising edge, CS hold after the last falling edge, and CS high time between packets last at least 500 ns. Faster rates may be agreed between both ends.

## 3. Data types

| Type | Encoding |
| --- | --- |
| u8, u16, u32, u64 | unsigned, little-endian |
| i8 | two's complement |
| char\[8\] | ASCII, left-aligned, padded with spaces |
| uvarint | protobuf base-128: 7 bits per byte, low group first, high bit set if more follow |

Every uvarint in QDF/1 holds a 32-bit value, so it is at most 5 bytes and the fifth byte is at most `0x0F`.

## 4. Packet

A packet is a 16-byte header, zero or more messages, and a 2-byte CRC. Its maximum length is 512 bytes. Messages never span packets.

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 0 | PacketLen | u16 | whole packet including CRC, 18 to 512 |
| 2 | MsgCount | u8 | number of messages; 0 is a heartbeat |
| 3 | Channel | u8 | feed channel |
| 4 | SeqNum | u32 | per channel, +1 per packet, wraps to 0 |
| 8 | SendTime | u64 | nanoseconds since midnight UTC |

The CRC is CRC-16/CCITT-FALSE (polynomial `0x1021`, initial value `0xFFFF`, no reflection, no final XOR) over all preceding bytes, sent little-endian. The CRC of the ASCII string `123456789` is `0x29B1`.

## 5. Messages

Each message starts with MsgLen (u8, the whole message) and MsgType (one ASCII byte). A receiver skips unknown types using MsgLen. Offsets below count from MsgLen.

### 5.1 Instrument definition, `I` (14 bytes)

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 2 | InstrID | u16 | identifier used by other messages |
| 4 | Symbol | char\[8\] | instrument name |
| 12 | PriceExp | i8 | price = integer × 10^PriceExp |
| 13 | LotSize | u8 | units per lot, 1 to 255 |

### 5.2 Book level, `L` (14 to 30 bytes)

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 2 | InstrID | u16 | instrument |
| 4 | TimeOffset | u32 | event time in ns after SendTime |
| 8 | Flags | u8 | bit 0: last message of a book event; other bits 0 |
| 9 | Level | u8 | 0 (best) to 9 |
| 10 | Quat | 4 uvarints | a, b, c, d |

### 5.3 Clear book, `C` (4 bytes)

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 2 | InstrID | u16 | remove all levels of this instrument |

## 6. The level quaternion

Each level is q = a + bi + cj + dk.

| Component | Meaning |
| --- | --- |
| a | bid price as an integer |
| b | bid quantity in lots |
| c | ask price minus a |
| d | ask quantity in lots |

The 4×4 matrix form is not sent, since its first column (a, b, c, d) determines it.

- With both sides present, the ask price is a + c. Crossed levels cannot be represented.
- Bid side empty: a = 0 and b = 0, so c is the ask price itself.
- Ask side empty: c = 0 and d = 0.
- Both sides empty: all four are 0.

An `L` message replaces the whole level. Levels are positional, so when a price is inserted or removed the publisher resends every level that moved. Bid prices fall and ask prices rise as Level increases.

## 7. Receiver rules

1. Discard a packet if CS rises mid-byte, the byte count differs from PacketLen, the CRC fails, or message lengths and MsgCount do not fit the packet exactly.
2. Apply nothing from a packet until all of it has passed these checks.
3. A discarded packet shows up as a SeqNum gap. On a gap, mark every book on that channel stale.
4. A stale book becomes valid again after a `C` for that instrument, its fresh `L` messages, and one with Flags bit 0 set. Ignore `L` messages for it before the `C`.
5. Show a book to consumers only at the end of a book event.
6. Ignore `L` and `C` messages for an instrument with no definition yet, and discard an `L` whose Level is above 9 or whose uvarints are invalid; treat that book as stale.

## 8. Publisher rules

Send a heartbeat after 1 second without traffic on a channel. At least every 5 seconds, send each instrument's `I`, then `C`, then all its non-empty levels, setting Flags bit 0 on the last. An empty book is sent as `C` followed by an all-zero level 0 with Flags bit 0 set.

## 9. Test vectors

All bytes are hexadecimal, in transmission order.

Packet 1001 at 09:30:00 defines instrument 42 as `ACME` (cents, lots of 100), then sets level 0 to 500 @ 101.25 bid and 400 @ 101.27 ask:

```
2f 00 02 01 e9 03 00 00 00 f0 d9 ce 1a 1f 00 00
0e 49 2a 00 41 43 4d 45 20 20 20 20 fe 64
0f 4c 2a 00 dc 05 00 00 01 00 8d 4f 05 02 04
39 b8
```

Packet 1002, a heartbeat one second later:

```
12 00 00 01 ea 03 00 00 00 ba 74 0a 1b 1f 00 00 b0 5e
```

Packet 1003, clearing instrument 42:

```
16 00 01 01 eb 03 00 00 00 84 0f 46 1b 1f 00 00
04 43 2a 00 97 a2
```

## 10. Reference code

Python encoder, bit-bang transmitter and packet parser. `cs`, `sck` and `data` are functions that set a pin; add the delays from section 2 on real hardware.

```python
import struct, binascii


def crc(b):
    return binascii.crc_hqx(b, 0xFFFF)


def uvarint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    out.append(n)
    return bytes(out)


def message(mtype, fields):
    return bytes([len(fields) + 2]) + mtype + fields


def packet(channel, seq, time_ns, msgs):
    body = b"".join(msgs)
    head = struct.pack(
        "<HBBIQ", 18 + len(body), len(msgs), channel, seq, time_ns
    )
    return head + body + struct.pack("<H", crc(head + body))


def send(pkt, cs, sck, data):
    cs(0)
    for byte in pkt:
        for i in range(7, -1, -1):
            data(byte >> i & 1)
            sck(1)
            sck(0)
    cs(1)


def parse(pkt):
    n, count, ch, seq, t = struct.unpack_from("<HBBIQ", pkt)
    if n != len(pkt) or crc(pkt[:-2]) != int.from_bytes(pkt[-2:], "little"):
        raise ValueError("bad packet")
    msgs, i = [], 16
    for _ in range(count):
        size = pkt[i]
        if size < 2 or i + size > n - 2:
            raise ValueError("bad message")
        msgs.append((chr(pkt[i + 1]), pkt[i + 2 : i + size]))
        i += size
    if i != n - 2:
        raise ValueError("trailing bytes")
    return ch, seq, t, msgs
```
