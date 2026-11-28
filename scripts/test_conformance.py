#!/usr/bin/env python3
import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import tempfile
import threading

# Thread-local storage to recycle report files per thread/worker and minimize filesystem metadata churn.
# For portability across Linux, macOS, BSD, and Windows (avoiding sharing violations/locks), we do not
# keep the file open in Python during the interpreter's run. Each worker owns one persistent path and
# opens/closes it before and after each subprocess invocation.
thread_local = threading.local()
temp_files_registry = []
registry_lock = threading.Lock()
runner_counter = 0
counter_lock = threading.Lock()
DEFAULT_TIMEOUT_SECONDS = 15 if os.name == "nt" else 5
EXPECTED_REPORT_SCHEMA = "chirp-run-report/v4"

# ANSI Escape Codes for Colors
COLOR_GREEN = "\033[92m"
COLOR_RED = "\033[91m"
COLOR_YELLOW = "\033[93m"
COLOR_RESET = "\033[0m"


def print_test_status(status, name, color, extra=""):
    status_padded = status.ljust(7)
    print(f"{color}{status_padded} {name}{COLOR_RESET}{extra}")


def safe_repr(value):
    return ascii(value)


def get_thread_info():
    if not hasattr(thread_local, "report_path"):
        global runner_counter
        report_fd, report_path = tempfile.mkstemp(suffix=".jsonl", prefix="chirp_report_")
        os.close(report_fd)
        thread_local.report_path = report_path
        with counter_lock:
            runner_counter += 1
            thread_local.runner_id = runner_counter
        with registry_lock:
            temp_files_registry.append(report_path)
    return thread_local.report_path, thread_local.runner_id


def expected_verdict(file_path, tests_dir):
    rel = os.path.relpath(file_path, tests_dir).replace(os.sep, "/")
    parts = rel.split("/")
    dir_parts = parts[:-1]
    filename = parts[-1]

    if "syntax" in dir_parts:
        return "syntax_failure", 1
    if "expectation_failure" in dir_parts:
        return "expectation_failure", 1
    if "panic" in dir_parts or filename.endswith("_panic.chirp"):
        return "panic", 101
    if "error" in dir_parts or filename.endswith("_error.chirp"):
        return "error", 1
    return "success", 0


def run_test(chirp_bin, file_path, tests_dir, timeout_seconds):
    report_path, runner_id = get_thread_info()

    try:
        with open(report_path, "w", encoding="utf-8"):
            pass
    except OSError as e:
        return False, f"Could not truncate report file {report_path}: {e}", False, runner_id

    expected_outcome, default_exit = expected_verdict(file_path, tests_dir)
    expected_stdout = None
    expected_stderr = None
    override_exit = None
    expect_test_failure = False
    expected_warnings = []
    report_error = None

    try:
        result = subprocess.run(
            [chirp_bin, "--test", "--run-report", report_path, file_path],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout_seconds,
        )
        report = {"diagnostics": [], "schema": None, "outcome": None}
        stage = 0
        if os.path.exists(report_path):
            with open(report_path, "r", encoding="utf-8") as f:
                for line in f:
                    line = line.strip()
                    if not line:
                        continue
                    event = json.loads(line)
                    if stage == 0 and "schema" in event:
                        report["schema"] = event["schema"]
                        stage = 1
                    elif stage == 1 and event.get("event") == "diagnostic":
                        report["diagnostics"].append(event)
                    elif stage == 1 and event.get("event") == "expectations":
                        expected_stdout = event.get("expected_stdout")
                        expected_stderr = event.get("expected_stderr")
                        override_exit = event.get("expected_exit")
                        expect_test_failure = event.get("expect_test_failure", False)
                        raw_warnings = event.get("expected_warnings")
                        if not isinstance(raw_warnings, list) or not all(
                            isinstance(w, str) for w in raw_warnings
                        ):
                            report_error = "Invalid expected_warnings in run report"
                            break
                        expected_warnings = raw_warnings
                        stage = 2
                    elif stage == 2 and event.get("event") == "expectation_checks":
                        report["expectation_checks"] = event.get("count", 0)
                        stage = 3
                    elif stage == 3 and event.get("event") == "outcome":
                        report["outcome"] = event.get("outcome")
                        stage = 4
                    else:
                        report_error = f"Unexpected or out-of-order run report event at stage {stage}: {event!r}"
                        break
        if report_error is None and stage != 4:
            report_error = "Incomplete run report"
    except json.JSONDecodeError as e:
        return False, f"Could not read run report: {e}", expect_test_failure, runner_id
    except subprocess.TimeoutExpired:
        return (
            False,
            f"Execution timed out after {timeout_seconds} seconds",
            expect_test_failure,
            runner_id,
        )

    expected_exit = override_exit if override_exit is not None else default_exit
    actual_exit = result.returncode
    actual_stdout = result.stdout
    actual_stderr = result.stderr
    actual_outcome = report.get("outcome")

    failures = []
    stderr_attached = False

    if report.get("schema") != EXPECTED_REPORT_SCHEMA:
        failures.append(
            f"Report schema mismatch: expected {EXPECTED_REPORT_SCHEMA!r}, got {report.get('schema')!r}"
        )
    elif report_error is not None:
        failures.append(report_error)

    if actual_exit != expected_exit:
        failures.append(
            f"Interpreter exit code mismatch: expected {expected_exit}, got {actual_exit}"
        )
        if actual_stderr:
            failures.append(f"Stderr output:\n{actual_stderr.strip()}")
            stderr_attached = True

    if actual_outcome != expected_outcome:
        failures.append(
            f"Run outcome mismatch: expected {expected_outcome!r}, got {actual_outcome!r}"
        )
        if actual_stderr and not stderr_attached:
            failures.append(f"Stderr output:\n{actual_stderr.strip()}")
            stderr_attached = True

    if expected_stdout is not None and actual_stdout != expected_stdout:
        failures.append(
            f"Stdout mismatch:\n  Expected: {safe_repr(expected_stdout)}\n  Actual:   {safe_repr(actual_stdout)}"
        )

    if expected_stderr is not None and actual_stderr != expected_stderr:
        failures.append(
            f"Stderr mismatch:\n  Expected: {safe_repr(expected_stderr)}\n  Actual:   {safe_repr(actual_stderr)}"
        )

    available_warnings = [
        d.get("code")
        for d in report["diagnostics"]
        if d.get("kind") == "warning" and isinstance(d.get("code"), str)
    ]
    for expected_code in expected_warnings:
        if expected_code in available_warnings:
            available_warnings.remove(expected_code)
        else:
            failures.append(f"Missing expected warning: {expected_code!r}")

    if failures:
        return False, "\n".join(failures), expect_test_failure, runner_id
    return True, "", expect_test_failure, runner_id


def find_test_files(tests_dir, exclude_dynamic_only=False):
    test_files = []
    for dirpath, dirnames, filenames in os.walk(tests_dir):
        pruned = []
        for d in sorted(dirnames):
            if d == "fixtures":
                continue
            if exclude_dynamic_only and d == "dynamic_only":
                continue
            pruned.append(d)
        dirnames[:] = pruned

        for filename in sorted(filenames):
            if filename.endswith(".chirp"):
                test_files.append(os.path.join(dirpath, filename))
    return sorted(test_files, key=lambda path: os.path.relpath(path, tests_dir))


def parse_args():
    parser = argparse.ArgumentParser(
        description="Run Chirp conformance test suite in sequential or parallel mode."
    )
    parser.add_argument("--filter", help="Filter tests by relative path substring")
    parser.add_argument(
        "-j",
        "--jobs",
        default="1",
        help="Run tests in parallel. Can be an integer or 'auto' (system CPU count). Defaults to 1.",
    )
    parser.add_argument(
        "--suite",
        help="Path to a custom test suite directory (defaults to tests/conformance/)",
    )
    parser.add_argument(
        "--exclude-dynamic-only",
        action="store_true",
        help="Skip fixtures under dynamic_only/ directories during discovery",
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=DEFAULT_TIMEOUT_SECONDS,
        help=f"Per-test timeout in seconds. Defaults to {DEFAULT_TIMEOUT_SECONDS} on this platform.",
    )
    parser.add_argument("chirp_bin", help="Path to the Chirp executable under test")

    args = parser.parse_args()

    if args.jobs == "auto":
        cpu_count = os.cpu_count()
        jobs = cpu_count if cpu_count is not None else 2
    elif re.match(r"^\d+$", args.jobs):
        jobs = max(1, int(args.jobs))
    else:
        jobs = 1

    return (
        args.chirp_bin,
        args.filter,
        jobs,
        args.suite,
        args.exclude_dynamic_only,
        args.timeout,
    )


def main():
    (
        chirp_bin,
        test_filter,
        jobs,
        suite_dir,
        exclude_dynamic_only,
        timeout_seconds,
    ) = parse_args()
    script_dir = os.path.dirname(os.path.abspath(__file__))
    root_dir = os.path.dirname(script_dir)

    if not os.path.exists(chirp_bin):
        print(
            f"Error: Chirp executable not found at '{chirp_bin}'. Did you build the project?"
        )
        sys.exit(1)

    if suite_dir:
        tests_dir = os.path.abspath(suite_dir)
    else:
        tests_dir = os.path.join(root_dir, "tests", "conformance")

    test_files = find_test_files(tests_dir, exclude_dynamic_only=exclude_dynamic_only)
    if test_filter is not None:
        test_files = [
            path
            for path in test_files
            if test_filter in os.path.relpath(path, tests_dir).replace(os.sep, "/")
        ]

    if not test_files:
        if test_filter is None:
            print(f"No .chirp tests found in {tests_dir}.")
        else:
            print(f"No .chirp tests matched filter: {test_filter}")
        sys.exit(1)

    test_word = "test" if len(test_files) == 1 else "tests"
    if test_filter is None:
        print(f"Running {len(test_files)} {test_word}...")
    else:
        print(f"Running {len(test_files)} {test_word} matching filter: {test_filter}")
    print("=" * 60)

    passed_count = 0
    failed_count = 0
    xfail_count = 0
    xpass_count = 0

    def handle_result(name, passed, detail, expect_test_failure):
        nonlocal passed_count, failed_count, xfail_count, xpass_count
        if passed:
            if expect_test_failure:
                print_test_status(
                    "[XPASS]",
                    name,
                    COLOR_RED,
                    " (Unexpectedly passed; please remove _expect_test_failure();)",
                )
                xpass_count += 1
            else:
                print_test_status("[PASS]", name, COLOR_GREEN)
                passed_count += 1
        else:
            if expect_test_failure:
                print_test_status("[XFAIL]", name, COLOR_YELLOW)
                xfail_count += 1
            else:
                print_test_status("[FAIL]", name, COLOR_RED)
                print("-" * 40)
                print(detail)
                print("-" * 40)
                failed_count += 1

    try:
        if jobs > 1:
            with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as executor:
                future_to_name = {
                    executor.submit(
                        run_test, chirp_bin, test_file, tests_dir, timeout_seconds
                    ): os.path.relpath(test_file, tests_dir)
                    for test_file in test_files
                }

                for future in concurrent.futures.as_completed(future_to_name):
                    name = future_to_name[future]
                    try:
                        passed, detail, expect_test_failure, _ = future.result()
                        handle_result(name, passed, detail, expect_test_failure)
                    except Exception as exc:
                        print_test_status(
                            "[ERROR]", name, COLOR_RED, f" raised an exception: {exc}"
                        )
                        failed_count += 1
        else:
            for test_file in test_files:
                name = os.path.relpath(test_file, tests_dir)
                try:
                    passed, detail, expect_test_failure, _ = run_test(
                        chirp_bin, test_file, tests_dir, timeout_seconds
                    )
                    handle_result(name, passed, detail, expect_test_failure)
                except Exception as exc:
                    print_test_status(
                        "[ERROR]", name, COLOR_RED, f" raised an exception: {exc}"
                    )
                    failed_count += 1
    finally:
        with registry_lock:
            for path in temp_files_registry:
                if os.path.exists(path):
                    try:
                        os.remove(path)
                    except OSError:
                        pass

    print("=" * 60)
    print(f"Summary: {passed_count} passed, {xfail_count} expected failures (XFAIL)")
    if xpass_count > 0 or failed_count > 0:
        print(
            f"Errors: {failed_count} unexpected failures, {xpass_count} unexpected passes (XPASS)"
        )
        sys.exit(1)
    else:
        sys.exit(0)


if __name__ == "__main__":
    main()
