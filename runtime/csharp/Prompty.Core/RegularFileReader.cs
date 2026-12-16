// Copyright (c) Microsoft. All rights reserved.
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Prompty.Core;

/// <summary>
/// Shared read primitive for <c>${file:...}</c> references. Only regular files are read;
/// FIFOs, sockets, and character/block devices are rejected with a <c>file_reference</c> error.
/// </summary>
/// <remarks>
/// .NET has no public file-type API. On Windows the opened handle is checked with
/// <c>GetFileType</c>. On Unix the path is checked with <c>stat</c> before opening (opening a
/// FIFO with no writer blocks in .NET) and the opened descriptor is checked with <c>fstat</c>,
/// both via the runtime's own <c>libSystem.Native</c> shim, whose file-status layout is
/// platform-independent. Limitation: if the path is replaced by a FIFO between the pre-open
/// check and the open, the open can block; the descriptor check still rejects it once opened.
/// If the native shim is unavailable (e.g. some NativeAOT configurations), only the
/// non-seekable check on the opened stream applies.
/// </remarks>
internal static class RegularFileReader
{
    /// <summary>Test seam: invoked with the full path after each successful read on this thread.</summary>
    [ThreadStatic]
    internal static Action<string>? ReadHook;

    /// <summary>Read a regular file as text, rejecting non-regular files.</summary>
    internal static string ReadAllText(string fullPath)
    {
        string text;
        if (OperatingSystem.IsWindows())
        {
            var attributes = File.GetAttributes(fullPath);
            if ((attributes & (FileAttributes.Device | FileAttributes.Directory)) != 0)
                throw NotRegular(fullPath);
            using var stream = new FileStream(fullPath, FileMode.Open, FileAccess.Read, FileShare.Read);
            if (GetFileType(stream.SafeFileHandle) != FileTypeDisk || !stream.CanSeek)
                throw NotRegular(fullPath);
            text = ReadStream(stream);
        }
        else
        {
            if (UnixIsRegular(fullPath, handle: null) == false)
                throw NotRegular(fullPath);
            using var stream = new FileStream(fullPath, FileMode.Open, FileAccess.Read, FileShare.Read);
            if (UnixIsRegular(null, stream.SafeFileHandle) == false || !stream.CanSeek)
                throw NotRegular(fullPath);
            text = ReadStream(stream);
        }

        ReadHook?.Invoke(fullPath);
        return text;
    }

    private static string ReadStream(FileStream stream)
    {
        using var reader = new StreamReader(stream, Encoding.UTF8, detectEncodingFromByteOrderMarks: true);
        return reader.ReadToEnd();
    }

    private static PromptyLoadException NotRegular(string fullPath) =>
        new("file_reference", $"Referenced path '{fullPath}' is not a regular file.");

    // --- Windows ---

    private const int FileTypeDisk = 0x0001;

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern int GetFileType(SafeFileHandle handle);

    // --- Unix (libSystem.Native PAL; mode bits are normalized across platforms) ---

    private const int PalTypeMask = 0xF000;
    private const int PalTypeRegular = 0x8000;

    [StructLayout(LayoutKind.Sequential)]
    private struct PalFileStatus
    {
        public int Flags;
        public int Mode;
        // Remaining fields are not read; reserve generous space for the native struct.
        public long R0, R1, R2, R3, R4, R5, R6, R7, R8, R9, R10, R11, R12, R13, R14, R15;
        public long R16, R17, R18, R19, R20, R21, R22, R23;
    }

    [DllImport("libSystem.Native", EntryPoint = "SystemNative_Stat", SetLastError = true)]
    private static extern int PalStat([MarshalAs(UnmanagedType.LPUTF8Str)] string path, out PalFileStatus output);

    [DllImport("libSystem.Native", EntryPoint = "SystemNative_FStat", SetLastError = true)]
    private static extern int PalFStat(SafeFileHandle fd, out PalFileStatus output);

    /// <summary>Return whether the target is a regular file, or <c>null</c> if it cannot be determined.</summary>
    private static bool? UnixIsRegular(string? path, SafeFileHandle? handle)
    {
        try
        {
            PalFileStatus status;
            var rc = handle is not null ? PalFStat(handle, out status) : PalStat(path!, out status);
            if (rc != 0)
                return null;
            return (status.Mode & PalTypeMask) == PalTypeRegular;
        }
        catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
        {
            return null;
        }
    }
}
