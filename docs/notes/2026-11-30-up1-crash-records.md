# UP-1: crash reports are appended as one record

Ported from upstream VIctory `a7560bf` ("Loader: append crash reports as single
records", #2033). Applied by hand across the `victory-loader` to `leonida-loader`
rename; the logic is unchanged.

## The bug

A crash report was written with `write!(f, "unix time ...\n{text}\n", ...)`, which
formats straight into the file and can turn into several `write` calls. When the
title crashes on more than one thread at once, two reports' fragments could land
interleaved in `crashes.log`, so a report was split by another's lines and could
not be read back.

## The fix

`append_to_log` now builds the whole record string first and `append_record` writes
it in one `write` call on a file opened for append. An append of one buffer is not
split by another appender, so each report stays whole. A short write returns an
error rather than being retried, since a retry could put another report between the
pieces. No lock is taken — the path runs from an exception handler.

Added `concurrent_crash_records_stay_together`: eight threads write sixteen 8 KiB
records each into a temporary file at once, and the test checks every record's
header, identifier and body stay together and all are present. Built with our own
code (a synthetic file, no game data), so it runs without the game.
