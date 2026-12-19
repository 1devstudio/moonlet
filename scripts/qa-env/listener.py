# listener.py <port> <log>: answers every request with 204 on 127.0.0.1 and logs it.
# Seed URLs point here, so a link or image that escapes a stub shows up in the log.
import http.server, sys, datetime
PORT, LOG = int(sys.argv[1]), sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def _log(self):
        with open(LOG, 'a') as f: f.write(f"{datetime.datetime.now().isoformat()} {self.command} {self.path} UA={self.headers.get('User-Agent')}\n")
        self.send_response(204); self.end_headers()
    # Every method, OPTIONS and any other included: a request that reached us is logged.
    def __getattr__(self, name):
        if name.startswith('do_'): return self._log
        raise AttributeError(name)
    def log_message(self, *a): pass
http.server.HTTPServer(('127.0.0.1', PORT), H).serve_forever()
