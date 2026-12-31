# unhfs

Version: 0.1 (Design Specification)

---

# Project Summary

unhfs is a Unix command-line utility that extracts files from Classic Macintosh
HFS disk images.

Its design philosophy is to be the HFS equivalent of GNU tar extraction.

Instead of requiring users to manually invoke:

    hmount
    hls
    hcopy
    humount

unhfs provides a single command that behaves similarly to:

    tar -x

using HFSTools as its backend.

This project is intended to become the standard Unix extractor for HFS images in
the same way that unzip extracts ZIP files or tar extracts tar archives.

---

# Primary Goals

The utility must:

• Be written in portable ANSI C (C99 preferred).

• Compile cleanly on Linux.

• Use CMake.

• Depend only on HFSTools and the standard C library.

• Never require root privileges.

• Preserve Macintosh resource forks.

• Preserve Finder metadata whenever possible.

• Be scriptable.

• Produce meaningful Unix exit codes.

---

# Philosophy

Users should never have to manually run:

    hmount
    hcopy
    hls
    humount

These become internal implementation details.

The user experience should instead be:

    unhfs image.dsk

or

    unhfs image.dsk Finder

or

    unhfs -t image.dsk

exactly like tar.

---

# Resource Fork Standard

This project intentionally adopts the existing HFSTools convention.

For every extracted Macintosh file:

    MyApplication

the data fork becomes

    MyApplication

and the resource fork becomes

    %MyApplication

This convention is already used by HFSTools and Retro68.

Do NOT invent another resource fork format.

Do NOT use:

    AppleDouble
    AppleSingle
    xattrs
    dot_ files

unless explicitly requested as a future compatibility mode.

The default extraction format is always:

    filename
    %filename

---

# Dependency

HFSTools is REQUIRED.

The project assumes the following commands exist:

    hmount
    humount
    hls
    hcopy

Future versions may optionally link directly against libhfs.

The first implementation should execute HFSTools binaries rather than
reimplement HFS parsing.

---

# Coding Standards

Use:

    C99

Indentation:

    4 spaces

Opening braces:

    K&R style

Example:

    if(condition)
    {
        ...
    }

Never mix tabs and spaces.

Avoid compiler-specific extensions.

The code should compile cleanly with:

    -Wall
    -Wextra
    -pedantic

---

# Architecture

The project should be modular.

Recommended layout:

src/

    main.c

        Entry point

    cli.c

        Command line parsing

    process.c

        Safe subprocess execution

    hfstools.c

        HFSTools interface

    walker.c

        Recursive directory traversal

    extract.c

        Extraction logic

    resource.c

        Resource fork handling

    pattern.c

        Wildcards

    util.c

        Helper functions

No module should call hmount or hcopy directly except hfstools.c.

---

# Command Line

Supported syntax should resemble tar whenever practical.

Examples:

Extract entire image

    unhfs Image.dsk

Extract one file

    unhfs Image.dsk ReadMe

Extract multiple files

    unhfs Image.dsk Finder ReadMe

List image

    unhfs -t Image.dsk

Verbose

    unhfs -v Image.dsk

Extract into directory

    unhfs -C output Image.dsk

Overwrite

    unhfs -o Image.dsk

Keep existing files

    unhfs -k Image.dsk

---

# Planned Options

Required

    -t
    -v
    -C
    -o
    -k

Future

    --strip-components

    --exclude

    --include

    --json

    --tree

    --verify

    --progress

---

# Extraction Rules

Directories are recreated.

Files are extracted.

Resource forks become %filename.

Existing directories are reused.

Permissions follow the user's umask.

Modification timestamps should be preserved if available.

Finder metadata may be preserved in a sidecar file in future versions.

---

# Error Handling

Return codes

0

Success

1

General error

2

HFSTools missing

3

Cannot mount image

4

Extraction failure

5

Invalid command line

All user-facing error messages go to stderr.

---

# Security

Never invoke:

    system()

Use:

    fork()

    execvp()

    pipe()

    waitpid()

Do not pass filenames through the shell.

Treat every filename as untrusted.

Correctly support:

    spaces

    quotes

    UTF-8

    shell metacharacters

---

# Performance

Mount the image only once.

Walk the directory tree only once when possible.

Avoid repeatedly launching hmount.

Avoid unnecessary temporary files.

---

# Testing

Every release should be tested against:

System 6 disks

System 7 disks

Mac OS 8 disks

Mac OS 9 disks

400K images

800K images

1.44MB images

large HFS images

files with resource forks

files without resource forks

empty folders

deep directory trees

filenames containing spaces

filenames containing Unicode

---

# Non-goals

This project does NOT:

edit HFS images

create HFS images

repair HFS images

modify Finder metadata

replace HFSTools

Those belong in separate utilities.

---

# Future Companion Projects

Potential related utilities:

mkhfs

Creates HFS images similarly to:

    tar -c

hfsinfo

Displays metadata.

hfscp

Copies files into mounted images.

hfsverify

Checks image integrity.

---

# AI Development Guidelines

When extending this project:

Maintain Unix philosophy.

Do not introduce unnecessary dependencies.

Keep the code modular.

Never duplicate HFSTools logic.

Preserve the %filename convention.

Prefer readability over cleverness.

Avoid global variables unless unavoidable.

Document every public function.

Keep interfaces stable.

Avoid breaking command-line compatibility.

---

# End Goal

A user should be able to replace:

    hmount image.dsk
    hcopy ...
    humount

with

    unhfs image.dsk

and receive a complete directory tree on Linux, including Macintosh resource
forks stored using the HFSTools %filename convention.

The utility should feel as natural to Unix users as tar, unzip, or cpio.
