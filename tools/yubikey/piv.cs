// What tools/yubikey/sign.ps1 needs to sign with a YubiKey: its PIV commands
// (NIST SP 800-73, and Yubico's additions as in yubico-piv-tool) over
// Windows' own smart card service, so nothing needs installing. Compiled by
// Windows PowerShell 5.1 (C# 5). Keys are made with Yubico's own tool.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace Transom {
  public class SignException : Exception { public SignException(string m) : base(m) {} }

  // A card to send commands to: the YubiKey, or the tests' pretend one.
  public interface ICard : IDisposable { byte[] Transmit(byte[] apdu); }

  public class WinCard : ICard {
    [DllImport("winscard.dll")] static extern int SCardEstablishContext(uint scope, IntPtr a, IntPtr b, out IntPtr ctx);
    [DllImport("winscard.dll")] static extern int SCardReleaseContext(IntPtr ctx);
    [DllImport("winscard.dll", CharSet = CharSet.Unicode, EntryPoint = "SCardListReadersW")] static extern int SCardListReaders(IntPtr ctx, string groups, char[] readers, ref int len);
    [DllImport("winscard.dll", CharSet = CharSet.Unicode, EntryPoint = "SCardConnectW")] static extern int SCardConnect(IntPtr ctx, string reader, uint share, uint protocols, out IntPtr card, out uint protocol);
    [DllImport("winscard.dll")] static extern int SCardDisconnect(IntPtr card, uint what);
    [DllImport("winscard.dll")] static extern int SCardTransmit(IntPtr card, ref IoRequest send, byte[] apdu, int len, IntPtr recv, byte[] answer, ref int answerLen);
    [StructLayout(LayoutKind.Sequential)] struct IoRequest { public uint Protocol; public uint Length; }

    IntPtr ctx, card; uint protocol;

    // The YubiKeys plugged in now (none when there is no reader at all:
    // Windows then doesn't even run its smart card service).
    public static string[] Readers() {
      IntPtr c;
      if (SCardEstablishContext(0, IntPtr.Zero, IntPtr.Zero, out c) != 0) return new string[0];
      try {
        int len = 0;
        if (SCardListReaders(c, null, null, ref len) != 0 || len == 0) return new string[0];
        var buf = new char[len];
        if (SCardListReaders(c, null, buf, ref len) != 0) return new string[0];
        var found = new List<string>();
        foreach (var r in new string(buf, 0, len).Split('\0')) if (r.IndexOf("yubi", StringComparison.OrdinalIgnoreCase) >= 0) found.Add(r);
        return found.ToArray();
      } finally { SCardReleaseContext(c); }
    }

    public WinCard(string reader) {
      int e = SCardEstablishContext(0, IntPtr.Zero, IntPtr.Zero, out ctx);
      if (e != 0) throw new SignException("Windows' smart card service: " + Why(e));
      // Exclusive: another program talking to the key would end the PIN's session.
      e = SCardConnect(ctx, reader, 1, 3, out card, out protocol);
      if (e != 0) { SCardReleaseContext(ctx); ctx = IntPtr.Zero; throw new SignException(Why(e)); }
    }

    static string Why(int e) {
      switch ((uint)e) {
        case 0x8010000B: return "another program is using the YubiKey (close Yubico Authenticator, for one)";
        // 1E, 1D: Windows stops its smart card service when the last key comes out.
        case 0x80100069: case 0x80100009: case 0x80100017: case 0x8010000C: case 0x8010001E: case 0x8010001D: return "the YubiKey was taken out";
        case 0x80100068: return "the YubiKey was reset by another program";
        default: return "error 0x" + e.ToString("X8");
      }
    }

    public byte[] Transmit(byte[] apdu) {
      var io = new IoRequest { Protocol = protocol, Length = 8 };
      var answer = new byte[4096]; int len = answer.Length;
      int e = SCardTransmit(card, ref io, apdu, apdu.Length, IntPtr.Zero, answer, ref len);
      if (e != 0) throw new SignException(Why(e));
      Array.Resize(ref answer, len);
      return answer;
    }

    // Reset on the way out, so the PIN has to be typed again.
    public void Dispose() {
      if (card != IntPtr.Zero) SCardDisconnect(card, 1);
      if (ctx != IntPtr.Zero) SCardReleaseContext(ctx);
      card = ctx = IntPtr.Zero;
    }
  }

  public class KeyInfo {
    public byte Algorithm, PinPolicy, TouchPolicy;
    public string Public;   // hex: the RSA modulus, or the Ed25519 public key
    public string Kind { get { return Algorithm == 0x07 ? "rsa2048" : Algorithm == 0xE0 ? "ed25519" : "another kind (0x" + Algorithm.ToString("x2") + ")"; } }
  }

  public class Piv : IDisposable {
    readonly ICard card;
    public string Version, Serial;
    int sw;

    public Piv(ICard c) {
      card = c;
      Send(0x00, 0xA4, 0x04, 0x00, new byte[] { 0xA0, 0x00, 0x00, 0x03, 0x08 });
      if (sw != 0x9000) throw new SignException("this YubiKey's PIV part is turned off (" + sw.ToString("x4") + ")");
      var v = Send(0x00, 0xFD, 0, 0, null);
      Version = sw == 0x9000 && v.Length == 3 ? v[0] + "." + v[1] + "." + v[2] : "unknown";
      var s = Send(0x00, 0xF8, 0, 0, null);
      Serial = sw == 0x9000 && s.Length == 4 ? (((uint)s[0] << 24) | ((uint)s[1] << 16) | ((uint)s[2] << 8) | s[3]).ToString() : "unknown";
    }

    public void Dispose() { card.Dispose(); }

    // One command, however long: in pieces of 255 bytes, its answer joined up.
    byte[] Send(byte cla, byte ins, byte p1, byte p2, byte[] data) {
      var answer = new List<byte>();
      int at = 0, all = data == null ? 0 : data.Length;
      do {
        int n = Math.Min(255, all - at);
        bool more = at + n < all;
        var apdu = new byte[n > 0 ? 6 + n : 5];
        apdu[0] = (byte)(cla | (more ? 0x10 : 0)); apdu[1] = ins; apdu[2] = p1; apdu[3] = p2;
        if (n > 0) { apdu[4] = (byte)n; Array.Copy(data, at, apdu, 5, n); }
        byte[] r;
        try { r = card.Transmit(apdu); } finally { Array.Clear(apdu, 0, apdu.Length); }
        Take(r, answer);
        at += n;
        if (sw != 0x9000 && (sw & 0xFF00) != 0x6100) return answer.ToArray();
      } while (at < all);
      while ((sw & 0xFF00) == 0x6100) Take(card.Transmit(new byte[] { 0, 0xC0, 0, 0, (byte)sw }), answer);
      return answer.ToArray();
    }

    void Take(byte[] r, List<byte> answer) {
      if (r.Length < 2) throw new SignException("the YubiKey gave no answer");
      for (int i = 0; i < r.Length - 2; i++) answer.Add(r[i]);
      sw = (r[r.Length - 2] << 8) | r[r.Length - 1];
    }

    // The PIN: 0 = right, otherwise the tries left plus one (1 = none left).
    public int Verify(byte[] pin) {
      var p = new byte[] { 255, 255, 255, 255, 255, 255, 255, 255 };
      if (pin.Length < 6 || pin.Length > 8) throw new SignException("a PIN has 6 to 8 characters");
      Array.Copy(pin, p, pin.Length);
      try { Send(0, 0x20, 0, 0x80, p); } finally { Array.Clear(p, 0, 8); }
      if (sw == 0x9000) return 0;
      if (sw == 0x6983) return 1;
      if ((sw & 0xFFF0) == 0x63C0) return (sw & 15) + 1;
      throw new SignException("the YubiKey refused the PIN (" + sw.ToString("x4") + ")");
    }

    // Whether the PIN has been given since the key was plugged in (asks
    // without giving one, which uses up no try).
    public bool Unlocked() { Send(0, 0x20, 0, 0x80, null); return sw == 0x9000; }

    public int TriesLeft() { Send(0, 0x20, 0, 0x80, null); return (sw & 0xFFF0) == 0x63C0 ? sw & 15 : sw == 0x6983 ? 0 : -1; }

    public KeyInfo Info(byte slot) {
      var m = Send(0, 0xF7, 0, slot, null);
      if (sw == 0x6D00) throw new SignException("this YubiKey's firmware (" + Version + ") is too old");
      if (sw != 0x9000) return null;
      var k = new KeyInfo();
      foreach (var t in Tlvs(m)) {
        if (t.Key == 1 && t.Value.Length > 0) k.Algorithm = t.Value[0];
        if (t.Key == 2 && t.Value.Length > 1) { k.PinPolicy = t.Value[0]; k.TouchPolicy = t.Value[1]; }
        if (t.Key == 4) foreach (var p in Tlvs(t.Value)) if (p.Key == 0x81 || p.Key == 0x86) k.Public = Hex(p.Value);
      }
      return k;
    }

    // A signature, or null when the key wasn't touched in time or the PIN
    // is needed (Unlocked says which).
    public byte[] Sign(byte slot, string kind, byte[] data) {
      byte alg = kind == "rsa2048" ? (byte)0x07 : (byte)0xE0;
      var r = Send(0, 0x87, alg, slot, Tlv(0x7C, Join(new byte[] { 0x82, 0 }, Tlv(0x81, alg == 0x07 ? Padded(data) : data))));
      if (sw == 0x6982) return null;
      if (sw != 0x9000) throw new SignException("the YubiKey wouldn't sign (" + sw.ToString("x4") + ")");
      foreach (var t in Tlvs(r)) if (t.Key == 0x7C) foreach (var s in Tlvs(t.Value)) if (s.Key == 0x82) return s.Value;
      throw new SignException("the YubiKey's answer has no signature in it");
    }

    // What RSA works on: the data's SHA-256 in a PKCS#1 v1.5 block.
    static byte[] Padded(byte[] data) {
      byte[] hash;
      using (var h = System.Security.Cryptography.SHA256.Create()) hash = h.ComputeHash(data);
      byte[] info = { 0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20 };
      var b = new byte[256];
      for (int i = 2; i < 256; i++) b[i] = 0xFF;
      b[1] = 1;
      b[256 - 32 - info.Length - 1] = 0;
      info.CopyTo(b, 256 - 32 - info.Length);
      hash.CopyTo(b, 256 - 32);
      return b;
    }

    public static string Hex(byte[] b) { var s = new StringBuilder(); foreach (var x in b) s.Append(x.ToString("x2")); return s.ToString(); }

    static byte[] Join(byte[] a, byte[] b) { var r = new byte[a.Length + b.Length]; a.CopyTo(r, 0); b.CopyTo(r, a.Length); return r; }

    public static byte[] Tlv(byte tag, byte[] v) {
      byte[] head = v.Length < 0x80 ? new byte[] { tag, (byte)v.Length } : v.Length < 0x100 ? new byte[] { tag, 0x81, (byte)v.Length } : new byte[] { tag, 0x82, (byte)(v.Length >> 8), (byte)v.Length };
      return Join(head, v);
    }

    public static List<KeyValuePair<int, byte[]>> Tlvs(byte[] b) {
      var all = new List<KeyValuePair<int, byte[]>>();
      int i = 0;
      while (i + 2 <= b.Length) {
        int tag = b[i++], len = b[i++];
        if (len >= 0x80) {
          int n = len & 0x7F;
          if (n == 0 || n > 2 || i + n > b.Length) break;
          len = 0;
          while (n-- > 0) len = (len << 8) | b[i++];
        }
        if (i + len > b.Length) break;
        var v = new byte[len];
        Array.Copy(b, i, v, 0, len);
        all.Add(new KeyValuePair<int, byte[]>(tag, v));
        i += len;
      }
      return all;
    }
  }
}
