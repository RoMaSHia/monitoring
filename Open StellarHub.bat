@echo off
rem Launch StellarHub without console window. Debug mode: python run.py --debug
start "" pythonw "%~dp0run.py" %*
