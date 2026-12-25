"""
rumdl: An extremely fast Markdown linter written in Rust.
"""

from importlib.metadata import PackageNotFoundError, version

try:
    __version__ = version("rumdl")
except PackageNotFoundError:
    # A source checkout may have no installed distribution.
    __version__ = None
