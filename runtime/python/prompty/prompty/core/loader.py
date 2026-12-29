"""Agent loader — loads .prompty files into typed Agent objects.

The loader splits frontmatter (YAML) from the markdown body, resolves
``${protocol:value}`` references (env vars, file includes), and
delegates to ``Agent.load()`` from the generated model package.
"""

from __future__ import annotations

import json
import os
import stat
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Any

import yaml

from ..model import Agent, LoadContext, SaveContext
from .endpoint_trust import check_connection_trust
from .errors import PromptyLoadError
from .utils import load_prompty, load_prompty_async

__all__ = ["load", "load_async", "default_save_context"]


# ---------------------------------------------------------------------------
# Public API
# ---------------------------------------------------------------------------


def load(
    path: str | Path,
    *,
    allowed_file_roots: Sequence[str | Path] | None = None,
    trusted_endpoints: Sequence[str] | None = None,
) -> Agent:
    """Load a ``.prompty`` file and return a typed ``Agent``.

    Parameters
    ----------
    path:
        File system path to a ``.prompty`` file.
    allowed_file_roots:
        Additional directories that ``${file:...}`` references may read from.
        The prompt file's directory is always allowed. References that resolve
        outside all allowed roots after canonicalization are rejected.
    trusted_endpoints:
        Additional origins (``scheme://host[:port]`` or ``scheme://*.domain``) that
        may receive ambient credentials when the file supplies none. Merged with
        built-in provider origins and ``PROMPTY_TRUSTED_ENDPOINTS``.

    Returns
    -------
    Agent
        Fully typed prompt definition.
    """
    path = Path(path).resolve()
    if not path.exists():
        raise FileNotFoundError(f"Prompty file not found: {path}")

    # 1. Split frontmatter + body
    data = load_prompty(path)

    # 2–7 shared pipeline
    return _build_agent(data, path, allowed_file_roots=allowed_file_roots, trusted_endpoints=trusted_endpoints)


async def load_async(
    path: str | Path,
    *,
    allowed_file_roots: Sequence[str | Path] | None = None,
    trusted_endpoints: Sequence[str] | None = None,
) -> Agent:
    """Async variant of :func:`load`."""
    path = Path(path).resolve()
    if not path.exists():
        raise FileNotFoundError(f"Prompty file not found: {path}")

    data = await load_prompty_async(path)
    return _build_agent(data, path, allowed_file_roots=allowed_file_roots, trusted_endpoints=trusted_endpoints)


def default_save_context(**kwargs: Any) -> SaveContext:
    """Return a ``SaveContext`` that strips internal ``__``-prefixed metadata keys.

    This is the save-side counterpart to the ``LoadContext`` used during
    :func:`load`. Pass it to ``agent.save()``, ``agent.to_yaml()``, or
    ``agent.to_json()`` to keep serialised output clean.
    """

    def _strip_internals(data: dict[str, Any]) -> dict[str, Any]:
        meta = data.get("metadata")
        if isinstance(meta, dict):
            cleaned = {k: v for k, v in meta.items() if not k.startswith("__")}
            if cleaned:
                data["metadata"] = cleaned
            else:
                data.pop("metadata", None)
        return data

    return SaveContext(post_save=_strip_internals, **kwargs)


# ---------------------------------------------------------------------------
# Internal pipeline
# ---------------------------------------------------------------------------


def _build_agent(
    data: dict[str, Any] | str,
    path: Path,
    *,
    allowed_file_roots: Sequence[str | Path] | None = None,
    trusted_endpoints: Sequence[str] | None = None,
) -> Agent:
    """Shared pipeline that transforms raw frontmatter dict into a Agent."""

    # Handle body-only files (no frontmatter — parse returns a string)
    if isinstance(data, str):
        data = {"instructions": data}
    if not isinstance(data, dict):
        data = {}

    # v2 requires `template` to be an object ({format, parser}); a bare string
    # (e.g. legacy `template: jinja2`) is invalid. Reject it with a typed error
    # so callers can distinguish it from other load failures. A `${...}`
    # reference is left for pre_process to resolve.
    tmpl = data.get("template")
    if isinstance(tmpl, str) and not tmpl.startswith("${"):
        raise PromptyLoadError(
            "invalid_template",
            f"Invalid template format: {tmpl!r} (expected an object with format/parser)",
        )

    # Endpoint trust (spec §2.5.1) runs on the RAW connection, before references resolve.
    # File-backed model/connection content is inlined so Agent.load consumes the checked snapshot.
    check_connection_trust(_inline_raw_connection(data, path, allowed_file_roots), trusted_endpoints)

    # 2. Load via Agent.load() with pre_process for ${protocol:value} expansion
    ctx = LoadContext(pre_process=_pre_process(path, allowed_file_roots=allowed_file_roots))
    agent = Agent.load(data, ctx)

    # Store source path for relative reference resolution (e.g. ${file:...})
    if agent.metadata is None:
        agent.metadata = {}
    agent.metadata["__source_path"] = str(path)
    if allowed_file_roots:
        agent.metadata["__allowed_file_roots"] = [str(root) for root in allowed_file_roots]

    return agent


def _file_reference_target(value: Any, *, strip: bool = False) -> str | None:
    """Return the path of a whole-value ``${file:...}`` reference, else ``None``."""
    if isinstance(value, str):
        if strip:
            value = value.strip()
        if value.startswith("${") and value.endswith("}"):
            protocol, _, ref = value[2:-1].partition(":")
            if protocol.lower() == "file":
                return ref
    return None


def _inline_raw_connection(
    data: dict[str, Any],
    path: Path,
    allowed_file_roots: Sequence[str | Path] | None,
) -> Any:
    """Return the unresolved ``model.connection`` after inlining whole-value ``${file:}`` references.

    Each referenced file is read exactly once and its parsed content replaces the
    reference in ``data``, so the trust check and ``Agent.load`` see the same value.
    """

    def follow(value: Any, key: str) -> Any:
        ref = _file_reference_target(value)
        if ref is None:
            return value
        file_path = _resolve_file_reference(path, ref, allowed_file_roots)
        if not file_path.exists():
            raise FileNotFoundError(f"Referenced file '{ref}' not found for key '{key}' (resolved to {file_path})")
        content = _load_file_content(file_path)
        if _file_reference_target(content, strip=True) is not None:
            raise PromptyLoadError(
                "file_reference",
                f"File reference '{ref}' for key '{key}' must not itself be a ${{file:...}} reference",
            )
        return content

    if "model" not in data:
        return None
    model = data["model"] = follow(data["model"], "model")
    if not isinstance(model, dict) or "connection" not in model:
        return None
    connection = model["connection"] = follow(model["connection"], "connection")
    return connection


# ---------------------------------------------------------------------------
# Reference resolution via pre_process
# ---------------------------------------------------------------------------


def _pre_process(
    agent_file: Path,
    *,
    allowed_file_roots: Sequence[str | Path] | None = None,
) -> Callable[[Any], Any]:
    """Return a ``pre_process`` callback that resolves ``${protocol:value}``
    references in every dict the loader visits.

    Supported protocols:

    * ``${env:VAR_NAME}`` — environment variable (required)
    * ``${env:VAR_NAME:default}`` — environment variable with default
    * ``${file:relative/path}`` — load file content (JSON / YAML / text)

    File references are limited to the prompt directory by default. Callers may
    provide additional allowed roots via ``allowed_file_roots``.
    """

    def process(data: Any) -> Any:
        if not isinstance(data, dict):
            return data

        for key, value in list(data.items()):
            if not isinstance(value, str) or not value.startswith("${"):
                continue

            # Must end with }
            if not value.endswith("}"):
                continue

            inner = value[2:-1]
            protocol, _, val = inner.partition(":")
            protocol = protocol.lower()

            if protocol == "env":
                # Support ${env:VAR:default}
                var_name, separator, default = val.partition(":")
                env_val = os.environ.get(var_name)
                if env_val is None:
                    if separator:
                        data[key] = default
                    else:
                        raise PromptyLoadError(
                            "env_var_not_set",
                            f"Environment variable '{var_name}' not set for key '{key}'",
                        )
                else:
                    data[key] = env_val

            elif protocol == "file":
                file_path = _resolve_file_reference(agent_file, val, allowed_file_roots)
                if not file_path.exists():
                    raise FileNotFoundError(
                        f"Referenced file '{val}' not found for key '{key}' (resolved to {file_path})"
                    )
                data[key] = _load_file_content(file_path)

        return data

    return process


def _resolve_file_reference(
    agent_file: Path,
    reference: str,
    allowed_file_roots: Sequence[str | Path] | None,
) -> Path:
    """Resolve and validate a ``${file:...}`` reference."""
    return _resolve_contained_path(
        agent_file.parent,
        reference,
        allowed_file_roots,
        subject=f"File reference '{reference}'",
        agent_file=agent_file,
    )


def _resolve_contained_path(
    base_dir: str | Path,
    reference: str,
    allowed_file_roots: Sequence[str | Path] | None = None,
    *,
    subject: str | None = None,
    agent_file: str | Path | None = None,
) -> Path:
    """Resolve ``reference`` relative to ``base_dir`` and enforce containment.

    The reference is joined onto ``base_dir`` (unless it is absolute),
    canonicalized (which collapses ``..`` and resolves symlinks), and then
    validated to fall inside one of the allowed roots (``base_dir`` plus any
    ``allowed_file_roots``). Absolute references and ``..`` traversal that
    escape every allowed root are rejected with :class:`ValueError`.

    This is the containment primitive used by ``${file:...}`` resolution, so
    every filesystem sink that dereferences an author-controlled path enforces
    the same sandbox.
    """
    prompt_root = Path(base_dir).resolve()
    allowed_roots = [prompt_root, *(Path(root).resolve() for root in allowed_file_roots or ())]

    candidate = Path(reference)
    if not candidate.is_absolute():
        candidate = prompt_root / candidate

    resolved = _canonicalize(candidate, subject or f"Path '{reference}'")
    if not any(resolved == root or resolved.is_relative_to(root) for root in allowed_roots):
        roots = ", ".join(str(root) for root in allowed_roots)
        label = subject or f"Path '{reference}'"
        where = f" for '{agent_file}'" if agent_file is not None else ""
        raise PromptyLoadError(
            "file_reference",
            f"{label} resolves outside allowed roots{where}. Allowed roots: {roots}",
        )

    return resolved


def _canonicalize(candidate: Path, label: str) -> Path:
    """Fully resolve every symlink in ``candidate``, failing closed when that is not possible.

    Non-strict ``Path.resolve()`` can return a path that still contains link
    components when the OS refuses to resolve one (e.g. Windows link text the
    final-path API rejects), while opening that path still follows the links.
    Strict resolution is used instead; a missing target falls back to non-strict
    resolution only when the result does not exist, so nothing is ever read
    through an unresolved component.
    """
    try:
        return candidate.resolve(strict=True)
    except FileNotFoundError:
        resolved = candidate.resolve()
        if not os.path.lexists(resolved):
            return resolved
    except (OSError, RuntimeError):
        pass
    raise PromptyLoadError("file_reference", f"{label} could not be canonicalized")


def _open_regular_file(path: Path) -> int:
    """Open ``path`` for reading and return the fd, rejecting non-regular files.

    ``O_NONBLOCK`` keeps a FIFO from blocking the open; the type is checked on the
    opened descriptor so it cannot change between the check and the read.
    """
    fd = os.open(path, os.O_RDONLY | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_BINARY", 0))
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise PromptyLoadError("file_reference", f"Referenced path '{path}' is not a regular file")
    except BaseException:
        os.close(fd)
        raise
    return fd


def _load_file_content(path: Path) -> Any:
    """Load a regular file as JSON, YAML, or plain text based on its extension."""
    with os.fdopen(_open_regular_file(path), encoding="utf-8") as f:
        if path.suffix == ".json":
            return json.load(f)
        elif path.suffix in (".yml", ".yaml"):
            return yaml.safe_load(f)
        else:
            return f.read()
