@echo off
title Whisper + RuBERT-tiny2 Intonation (Intel Arc B580)
chcp 65001 >nul
cd /d "C:\Intel\whisper\experiments"
"E:\Python\python.exe" voice_typing_intonation.py
if errorlevel 1 pause
