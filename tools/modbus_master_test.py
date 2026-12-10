"""Modbus RTU 主站测试端：连上后发一帧读请求，打印从站应答。"""

import socket
import sys
import time


def crc16(data: bytes) -> int:
    crc = 0xFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            if crc & 1:
                crc = (crc >> 1) ^ 0xA001
            else:
                crc >>= 1
    return crc


def frame(pdu: bytes) -> bytes:
    body = bytes([1]) + pdu
    return body + crc16(body).to_bytes(2, "little")


srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 15020))
srv.listen(1)
print("listening", flush=True)
srv.settimeout(60)
conn, _ = srv.accept()
print("connected", flush=True)
conn.settimeout(5)
# 读保持寄存器 0..1
conn.sendall(frame(bytes([0x03, 0x00, 0x00, 0x00, 0x02])))
try:
    reply = conn.recv(64)
    print("reply:", reply.hex(" ").upper(), flush=True)
except Exception as e:
    print("no reply:", e, flush=True)
time.sleep(2)
conn.close()
srv.close()
