"""A site on sandō in Python: a Flask app whose page links its stylesheet by
the name sdo published it under, and which serves the published assets
itself. gunicorn runs it, under sdo and in production alike."""

import json
import os
from pathlib import Path

from flask import Flask, abort, render_template, send_from_directory

IMMUTABLE = "public, max-age=31536000, immutable"
HOUR = "public, max-age=3600"


class Assets:
    """The files sdo published into SANDO_ASSETS, with the manifest naming
    each: style.css as style.1a2b3c4d.css."""

    def __init__(self, directory: str) -> None:
        self.directory = Path(directory)
        self.manifest = self.directory / "sando-manifest.json"
        self.stamp: tuple[int, int] | None = None
        self.names: dict[str, str] = {}
        self.hashed: dict[str, bool] = {}
        self.refresh()

    def refresh(self) -> None:
        """Reads the manifest again when it has changed on disk, since sdo dev
        publishes a changed stylesheet under its new name without restarting
        the app."""
        stat = self.manifest.stat()
        stamp = (stat.st_mtime_ns, stat.st_size)
        if stamp == self.stamp:
            return
        self.names = json.loads(self.manifest.read_text())
        self.hashed = {published: published != source for source, published in self.names.items()}
        self.stamp = stamp

    def href(self, name: str) -> str:
        """The URL of the asset published for `name`, for templates."""
        self.refresh()
        return "/" + self.names[name]


assets = Assets(os.environ["SANDO_ASSETS"])
app = Flask(__name__, static_folder=None)
app.jinja_env.globals["asset"] = assets.href


@app.get("/healthz")
def healthz():
    return "ok"


@app.get("/")
def index():
    return render_template("index.html", stack=["Flask", "Jinja", "gunicorn"])


@app.get("/<path:name>")
def published(name: str):
    """Each published name, a hashed one to be cached for a year and a fixed
    one for an hour; anything else is not found."""
    assets.refresh()
    if name not in assets.hashed:
        abort(404)
    response = send_from_directory(assets.directory, name)
    response.headers["Cache-Control"] = IMMUTABLE if assets.hashed[name] else HOUR
    return response
