"""fakehouse.py [entità] [cambi al secondo] [tablet]: un Home Assistant finto, per provare l'app sul tablet senza una casa.

Se c'è, `tablet` è un file il cui testo è l'indirizzo del tablet: allora è questo programma che chiama, e serve il
firmware con `house-test`, dove l'app aspetta sulla porta 8123. Così non si apre niente nel firewall del PC.

Nome utente "casa", password "prova". Dà aree, dispositivi ed entità inventati, risponde ai comandi con lo stato nuovo, e
cambia di continuo i sensori. Non stampa mai indirizzi di rete.
"""
import asyncio, base64, hashlib, json, random, sys, time
from datetime import datetime, timezone

COUNT = int(sys.argv[1]) if len(sys.argv) > 1 else 800
RATE = float(sys.argv[2]) if len(sys.argv) > 2 else 20
TABLET = open(sys.argv[3]).read().strip() if len(sys.argv) > 3 else None
PORT = 8123
START = time.perf_counter()
ROOMS = ["Cucina", "Salotto", "Bagno", "Camera", "Studio", "Garage", "Giardino", "Ingresso"]


def say(*what):
    print(f"{time.perf_counter() - START:8.2f}", *what, flush=True)


def when():
    return datetime.now(timezone.utc).isoformat()


def build():
    states, entries, devices = {}, [], []
    for i in range(COUNT):
        room, d = i % len(ROOMS), i // 4
        if d == len(devices):
            devices.append({"id": f"dev{d:05}", "name": f"Dispositivo {d}", "name_by_user": None, "area_id": f"room{room}", "manufacturer": "Acme", "model": f"M{d % 9}", "disabled_by": None, "config_entries": ["x" * 32], "identifiers": [["acme", str(d)]], "sw_version": "1.0"})
        kind = ["light", "sensor", "binary_sensor", "switch", "sensor", "climate", "cover", "automation"][i % 8]
        name, at = f"{kind.replace('_', ' ').capitalize()} {ROOMS[room]} {i}", {}
        state = "off"
        if kind == "light":
            at = {"supported_color_modes": ["color_temp", "hs"], "min_color_temp_kelvin": 2200, "max_color_temp_kelvin": 6500, "color_mode": None, "brightness": None, "supported_features": 44, "effect_list": ["Arcobaleno", "Candela"]}
        elif kind == "sensor":
            state, at = "20.0", {"unit_of_measurement": "°C", "device_class": "temperature", "state_class": "measurement"}
        elif kind == "binary_sensor":
            at = {"device_class": "motion"}
        elif kind == "climate":
            state, at = "heat", {"hvac_modes": ["off", "heat"], "min_temp": 7, "max_temp": 30, "target_temp_step": 0.5, "temperature": 20.5, "current_temperature": 19.4, "supported_features": 385}
        elif kind == "cover":
            state, at = "open", {"current_position": 60, "supported_features": 15}
        eid = f"{kind}.finto_{i:05}"
        states[eid] = {"entity_id": eid, "state": state, "attributes": {**at, "friendly_name": name}, "last_changed": when(), "last_reported": when(), "last_updated": when(), "context": {"id": "01JFFFFFFFFFFFFFFFFFFFFFFF", "parent_id": None, "user_id": None}}
        entries.append({"ei": eid, "di": f"dev{d:05}", "pl": "acme", "lb": []})
    return states, entries, devices


STATES, ENTRIES, DEVICES = build()


def frame(text):
    b = text.encode()
    n = len(b)
    head = bytes([0x81, n]) if n < 126 else bytes([0x81, 126]) + n.to_bytes(2, "big") if n < 65536 else bytes([0x81, 127]) + n.to_bytes(8, "big")
    return head + b


async def message(r):
    h = await r.readexactly(2)
    n = h[1] & 127
    if n > 125:
        n = int.from_bytes(await r.readexactly(2 if n == 126 else 8), "big")
    mask = await r.readexactly(4)
    data = bytes(b ^ mask[i % 4] for i, b in enumerate(await r.readexactly(n)))
    return json.loads(data) if h[0] == 0x81 else None if h[0] == 0x88 else {}


def act(m):
    """Lo stato nuovo dopo un comando."""
    s = STATES[m["target"]["entity_id"]]
    data, service = m.get("service_data", {}), m["service"]
    if service == "turn_on":
        s["state"] = "on"
        if m["domain"] == "light":
            s["attributes"]["brightness"] = round(data["brightness_pct"] * 2.55) if "brightness_pct" in data else s["attributes"].get("brightness") or 255
            s["attributes"].update({k: v for k, v in data.items() if k in ("hs_color", "color_temp_kelvin")})
    elif service == "turn_off":
        s["state"] = "off"
    elif service == "set_temperature":
        s["attributes"]["temperature"] = data["temperature"]
    elif service == "set_hvac_mode":
        s["state"] = data["hvac_mode"]
    else:
        raise ValueError(service)
    s["last_changed"] = when()
    return s


async def live(r, w, key):
    accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
    w.write(f"HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode())
    send = lambda o: w.write(frame(json.dumps(o, ensure_ascii=False)))
    send({"type": "auth_required", "ha_version": "2026.11.3"})
    m = await message(r)
    assert m["access_token"] == "breve"
    send({"type": "auth_ok", "ha_version": "2026.11.3"})
    events = 0
    changing = None

    def changed(s):
        send({"id": events, "type": "event", "event": {"event_type": "state_changed", "data": {"entity_id": s["entity_id"], "old_state": s, "new_state": s}, "origin": "LOCAL", "time_fired": when()}})

    async def weather():
        sensors = [k for k in STATES if k.startswith("sensor.")]
        while RATE > 0:
            await asyncio.sleep(1 / RATE)
            s = STATES[random.choice(sensors)]
            s["state"] = f"{random.uniform(18, 24):.2f}"
            changed(s)

    try:
        while (m := await message(r)) is not None:
            kind, result = m.get("type"), None
            if kind == "subscribe_events":
                events = m["id"]
                changing = asyncio.ensure_future(weather())
            elif kind == "config/area_registry/list":
                result = [{"area_id": f"room{i}", "name": n, "floor_id": None} for i, n in enumerate(ROOMS)]
            elif kind == "config/device_registry/list":
                result = DEVICES
            elif kind == "config/entity_registry/list_for_display":
                result = {"entity_categories": {"0": "config"}, "entities": ENTRIES}
            elif kind == "get_states":
                result = list(STATES.values())
                say("stati:", len(json.dumps(result, ensure_ascii=False)) // 1024, "KB")
            elif kind == "ping":
                send({"id": m["id"], "type": "pong"})
                continue
            elif kind == "call_service":
                say("comando:", m["domain"], m["service"], json.dumps(m["service_data"]), m["target"]["entity_id"])
                try:
                    s = act(m)
                except (KeyError, ValueError) as e:
                    send({"id": m["id"], "type": "result", "success": False, "error": {"code": "x", "message": f"Non conosco {e}"}})
                    continue
                changed(s)
            send({"id": m["id"], "type": "result", "success": True, "result": result})
            await w.drain()
    finally:
        if changing:
            changing.cancel()


async def serve(r, w):
    try:
        head = (await r.readuntil(b"\r\n\r\n")).decode()
        field = lambda k: next((l.split(":", 1)[1].strip() for l in head.split("\r\n") if l.lower().startswith(k)), "")
        path = head.split(" ", 2)[1]
        say(head.split("\r\n")[0])
        if path == "/api/websocket":
            return await live(r, w, field("sec-websocket-key"))
        body = (await r.readexactly(int(field("content-length") or 0))).decode()
        status = 200
        if path == "/auth/login_flow":
            out = {"type": "form", "flow_id": "f1", "errors": {}, "step_id": "init"}
        elif path == "/auth/login_flow/f1":
            d = json.loads(body)
            good = (d["username"], d["password"]) == ("casa", "prova")
            out = {"type": "create_entry", "result": "codice"} if good else {"type": "form", "errors": {"base": "invalid_auth"}, "step_id": "init"}
        elif path == "/auth/token":
            out = {"access_token": "breve", "refresh_token": "lungo", "expires_in": 1800}
        elif path == "/auth/revoke":
            out = {}
        else:
            status, out = 404, {}
        text = json.dumps(out).encode()
        w.write(f"HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {len(text)}\r\n\r\n".encode() + text)
        await w.drain()
    except (asyncio.IncompleteReadError, ConnectionError):
        pass
    finally:
        w.close()
        say("chiuso")


async def call():
    """Tiene sempre pronto un collegamento libero col tablet: quando l'app lo usa, se ne prepara un altro."""
    while True:
        try:
            r, w = await asyncio.wait_for(asyncio.open_connection(TABLET, PORT), 1)
        except (OSError, asyncio.TimeoutError):
            await asyncio.sleep(0.05)
            continue
        asyncio.ensure_future(serve(r, w))


async def main():
    if TABLET:
        say("casa finta pronta,", COUNT, "entità, chiama il tablet")
        return await call()
    s = await asyncio.start_server(serve, "0.0.0.0", PORT)
    say("casa finta pronta,", COUNT, "entità,", RATE, "cambi al secondo")
    async with s:
        await s.serve_forever()


asyncio.run(main())
