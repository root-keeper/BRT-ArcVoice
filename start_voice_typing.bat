@echo off
title Whisper Voice Typing (Intel Arc B580 - XMX)
chcp 65001 >nul
cd /d "C:\Intel\whisper"
"E:\Python\python.exe" voice_typing.py
if errorlevel 1 pause
