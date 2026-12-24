@echo off
rem Starts the newest Windows test build and follows its log (runs test-run.ps1).
rem Usage: test-run.cmd [-LogsOnly] [-Config <folder>]
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0test-run.ps1" %*
rem Keep the window open after a double-click when something went wrong.
if errorlevel 1 pause
