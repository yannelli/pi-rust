"""Command line entry point: run the HTTP server and one worker thread."""

import argparse
import logging
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from jobq.api.routes import Application, Request
from jobq.settings import load_settings

log = logging.getLogger("jobq")


def build_handler(app: Application) -> type[BaseHTTPRequestHandler]:
    """Adapt the application to the standard library request handler."""

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            self._serve("GET")

        def do_POST(self) -> None:
            self._serve("POST")

        def _serve(self, method: str) -> None:
            length = int(self.headers.get("Content-Length") or 0)
            request = Request(
                method=method,
                path=self.path,
                headers={k.lower(): v for k, v in self.headers.items()},
                body=self.rfile.read(length) if length else b"",
                remote_addr=self.client_address[0],
            )
            response = app.handle(request)
            payload = response.encode()
            self.send_response(response.status)
            for name, value in response.headers.items():
                self.send_header(name, value)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    return Handler


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="jobq")
    parser.add_argument("--config", type=Path, help="path to an INI file")
    args = parser.parse_args(argv)

    logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
    settings = load_settings(args.config)
    app = Application(settings)

    stop = threading.Event()
    worker = threading.Thread(target=app.worker.run_forever, args=(stop,), daemon=True)
    worker.start()

    address = (settings.host, settings.port)
    with ThreadingHTTPServer(address, build_handler(app)) as server:
        log.info("listening on %s:%s", *address)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            log.info("shutting down")
        finally:
            stop.set()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
