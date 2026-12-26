' Opens Discord (Phoenix) with Phencord and no console window.
' The Discord shortcuts and the login entry open this file, see install-main.ps1.
Dim sh, fso, root, extra, i
Set sh  = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
root = fso.GetParentFolderName(WScript.ScriptFullName)
extra = ""
For i = 0 To WScript.Arguments.Count - 1
  If WScript.Arguments(i) = "--start-inactive" Then extra = " -StartInactive"
Next
sh.Run "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & root & "\launch.ps1""" & extra, 0, False
