@rem manny shell integration for cmd, the Windows Command Prompt.
@rem
@rem cmd has no startup file. Run this once instead, and every Command Prompt
@rem opened after that is set up:
@rem
@rem     reg add "HKCU\Software\Microsoft\Command Processor" /v AutoRun /d "doskey manny=manny.exe --fill $*" /f
@rem
@rem If "reg query" on that key shows an AutoRun value already, keep it: put
@rem it in front of the doskey part, with an ampersand between the two.
@rem
@rem   manny (request)   types the suggested command onto your next prompt
@rem
@rem The command is only typed in for you. Nothing runs until you press
@rem Enter. Batch files and pipes get the plain command, as they always did.
@doskey manny=manny.exe --fill $*
