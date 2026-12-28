# jobq

A small HTTP service that accepts background jobs, stores them in memory and
runs them with registered handlers. Python 3.12, standard library only.

## Running

    python -m jobq --config jobq.example.ini

## API

| Method | Path          | Purpose                  |
|--------|---------------|--------------------------|
| POST   | `/jobs`       | Submit a job             |
| GET    | `/jobs/{id}`  | Read the state of a job  |
| GET    | `/health`     | Queue depth and liveness |

Send your client name in the `X-Client-Id` header. A job body looks like:

    {"kind": "echo", "payload": {"text": "hello"}}

## Configuration

Settings are read from built-in defaults, then an INI file, then environment
variables named `JOBQ_<SECTION>_<KEY>`. Later sources win.

## Layout

- `jobq/api/`: routing and request guards
- `jobq/limits/`: rate limiting
- `jobq/queue/`: job storage and execution

## Tests

    python -m unittest discover -s tests
