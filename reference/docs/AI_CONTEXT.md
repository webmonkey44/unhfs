# AI_CONTEXT.md

Status, 2026-12-31: unhfs no longer runs hfsutils. It reads images with
the bundled libhfs directly (no hmount, hcopy or hls, no temporary
files), and a Rust port in the repository root must match its output
byte for byte (tests/). The rules below about HFSTools, process.c and
hfstools.c describe the old design. Still valid: tar-like behaviour,
NAME and %NAME forks, hostile names, and the HFSNode name fields.


Version: 1.0

---

# Purpose

This document exists to give AI coding assistants enough context to make
high-quality modifications to the unhfs project without needing to infer the
project's architecture or design philosophy.

Treat this file as the authoritative development context.

If this file conflicts with implementation, implementation bugs should be fixed
to match this specification unless there is a documented reason otherwise.

---

# One Sentence Summary

unhfs is "tar -x for Classic Macintosh HFS disk images."

---

# Project Mission

Hide HFSTools behind a clean Unix command.

Users should never need to manually execute:

    hmount
    hcopy
    hls
    humount

The project exists to automate those tools.

---

# Design Philosophy

The utility should feel like:

    tar

not like:

    hcopy

HFSTools is an implementation detail.

---

# Important Rules

## Rule 1

Never expose HFSTools internals to users.

Bad:

    hmount failed.

Good:

    Unable to mount HFS image.

---

## Rule 2

Never invoke the shell.

Never use:

    system()

Always use:

    fork()

    execvp()

    pipe()

---

## Rule 3

Never lose resource forks.

Every Macintosh file must extract as:

    filename

and

    %filename

if a resource fork exists.

---

## Rule 4

Do not invent another resource fork format.

The project intentionally follows the existing HFSTools standard.

---

## Rule 5

Mount once.

Walk once.

Extract.

Unmount.

Do not repeatedly mount images.

---

# Primary Dependency

HFSTools.

Assume:

    hmount

    humount

    hcopy

    hls

exist.

Do not rewrite HFS parsing.

---

# Architecture

main.c

↓

cli.c

↓

extract.c

↓

walker.c

↓

hfstools.c

↓

HFSTools executables

Every layer only communicates with adjacent layers.

---

# Module Responsibilities

main.c

Program entry.

Nothing else.

cli.c

Command-line parsing.

No extraction logic.

process.c

Launch subprocesses safely.

Capture stdout/stderr.

Never parse shell syntax.

hfstools.c

Only place that knows about hmount/hcopy.

walker.c

Directory traversal.

extract.c

Coordinates extraction.

resource.c

Creates %filename files.

pattern.c

Wildcard matching.

util.c

Generic helper functions.

---

# Coding Style

Language:

C99

Compiler warnings:

Wall

Wextra

pedantic

Indentation:

4 spaces

Brace style:

K&R

No tabs.

Maximum function length:

~100 lines preferred.

Prefer many small functions.

---

# Memory Rules

Caller owns returned memory unless documented otherwise.

No hidden allocations.

Avoid globals.

Free everything.

No leaks.

---

# Error Handling

Return integers.

stderr for user errors.

stdout only for requested output.

Never call exit() from library code.

Only main() exits.

---

# Security

Treat every filename as hostile.

Never trust shell escaping.

Always use execvp().

Reject path traversal.

Reject malformed filenames.

---

# Performance

Avoid launching HFSTools repeatedly.

Prefer one traversal.

Cache results if necessary.

Do not prematurely optimize.

Correctness comes first.

---

# Feature Priorities

Highest

Reliable extraction

Resource forks

Correct filenames

Correct directories

Medium

Metadata

JSON

Progress bars

Lowest

Colors

Fancy UI

Plugins

---

# Things To Avoid

Do not:

rewrite HFSTools

parse HFS manually

add unnecessary dependencies

hide errors

duplicate logic

overcomplicate APIs

---

# Future Expansion

Potential sibling projects:

mkhfs

hfscp

hfsverify

hfsinfo

Design unhfs so common code can eventually move into:

libunhfs

---

# If You Are An AI

Before writing code ask yourself:

Does this make unhfs behave more like tar?

Does this preserve resource forks?

Does this reduce user interaction with HFSTools?

Does this improve maintainability?

If any answer is "no", reconsider the implementation.

---

# End Goal

The user should be able to type

    unhfs MyDisk.dsk

and obtain a normal Unix directory tree containing both data forks and resource
forks, without needing to know anything about HFSTools.

That is the definition of success.


## Architectural Boundaries

The current architecture has intentionally strong separation between modules.

When making changes, preserve these boundaries.

### walk.c

Responsible only for:

- Parsing `hls -R -l` output.
- Tracking recursive directory state.
- Constructing an `HFSNode`.
- Invoking the callback.

walk.c must never:

- call hcopy
- mount or unmount images
- extract resources
- perform filesystem writes
- know anything about extraction policy

### extract.c

Responsible only for extraction.

It should consume `HFSNode` objects produced by the walker.

It should never parse `hls` output directly.

### process.c

Responsible only for process execution.

It should not know anything about HFS, filesystems, Macintosh metadata, or extraction logic.

### hfstools.c

Responsible only for wrapping HFSTools commands.

It should not contain extraction policy or parsing logic.

### diskcopy.c

Responsible only for DiskCopy image conversion.

It should not perform extraction.

## HFSNode Design

The current HFSNode structure is intentional.

It intentionally stores multiple representations of the same filename.

Do NOT simplify this into a single path.

Current fields include:

- macos_filename
- unix_filename
- unix_path
- hfs_path

Although these appear redundant, they solve numerous real-world HFS edge cases including:

- filenames containing '/'
- Unicode replacement of slash characters
- Macintosh pathname generation
- Unix pathname generation
- avoiding repeated lossy conversions
- preventing reconstruction bugs
- preserving the original filename exactly as reported by hls

These fields were introduced after discovering real extraction failures on archival Macintosh software.

Future code should preserve this design unless every known edge case has been demonstrated to work with a replacement.

Adding additional cached path representations is acceptable.

Removing existing ones is discouraged.

## Things to Avoid

Avoid architectural drift.

In particular:

- Do not let walk.c call hcopy.
- Do not let extract.c parse hls output.
- Do not let process.c know about HFS.
- Do not let hfstools.c perform extraction policy.
- Do not duplicate HFS path generation in multiple modules.
- Do not reconstruct HFS paths manually outside the shared helpers.
- Do not collapse HFSNode into a single filename/path representation.
- Do not remove "redundant" filename fields without testing against real Macintosh media.


## Practical Design Philosophy

Correct extraction of historical Macintosh media takes precedence over theoretical elegance.

Some structures appear redundant because they preserve information that would otherwise be lost during conversion between Macintosh HFS paths, Unix paths, and sanitized filenames.

When choosing between a simpler architecture and a more reliable extractor, prefer reliability.

