// A pretend YubiKey, for testing tools/yubikey/sign.ps1 without one: it
// takes the same commands (in pieces, longer answers fetched with GET
// RESPONSE), and its signatures are real ones, by keys made as it starts.
using System;
using System.Collections.Generic;
using System.Numerics;
using System.Security.Cryptography;

namespace Transom {
  public class FakeCard : ICard {
    public string Pin = "471108";
    public int Tries = 3, Pins = 0, Signed = 0, MissTouches = 0, ForgetPinAfter = -1;
    public bool Closed;
    readonly RSAParameters rsa;
    readonly byte[] seed = new byte[32];
    readonly List<byte> sofar = new List<byte>();
    byte[] rest = new byte[0];
    bool unlocked, selected;

    public FakeCard() {
      using (var r = new RSACryptoServiceProvider(2048)) { r.PersistKeyInCsp = false; rsa = r.ExportParameters(true); }
      using (var g = RandomNumberGenerator.Create()) g.GetBytes(seed);
    }

    public byte[] Modulus { get { return rsa.Modulus; } }
    public byte[] EdPublic { get { return Ed.Public(seed); } }
    public void Dispose() { unlocked = selected = false; Closed = true; }

    static byte[] Cat(params byte[][] all) { var l = new List<byte>(); foreach (var a in all) l.AddRange(a); return l.ToArray(); }
    static byte[] Sw(int sw) { return new[] { (byte)(sw >> 8), (byte)sw }; }

    // At most 256 bytes at a time, as the real one.
    byte[] Give(byte[] b) {
      int n = Math.Min(256, b.Length);
      var now = new byte[n]; Array.Copy(b, now, n);
      rest = new byte[b.Length - n]; Array.Copy(b, n, rest, 0, rest.Length);
      return Cat(now, rest.Length == 0 ? Sw(0x9000) : Sw(0x6100 | (rest.Length > 255 ? 0 : rest.Length)));
    }

    public byte[] Transmit(byte[] a) {
      int lc = a.Length > 5 ? a[4] : 0;
      if (a.Length > 5 && a.Length != 6 + lc) return Sw(0x6700);
      for (int i = 0; i < lc; i++) sofar.Add(a[5 + i]);
      if (sofar.Count > 3072) { sofar.Clear(); return Sw(0x6700); }
      if ((a[0] & 0x10) != 0) return Sw(0x9000);
      var data = sofar.ToArray(); sofar.Clear();
      if (a[1] == 0xC0) return Give(rest);
      if (a[1] == 0xA4) { selected = Piv.Hex(data) == "a000000308"; return Sw(selected ? 0x9000 : 0x6A82); }
      if (!selected) return Sw(0x6D00);
      switch (a[1]) {
        case 0xFD: return Give(new byte[] { 5, 7, 4 });
        case 0xF8: return Give(new byte[] { 0, 1, 2, 3 });
        case 0x20:
          if (data.Length == 0) return Sw(unlocked ? 0x9000 : Tries == 0 ? 0x6983 : 0x63C0 | Tries);
          Pins++;
          if (Tries == 0) return Sw(0x6983);
          var want = new byte[8]; for (int i = 0; i < 8; i++) want[i] = i < Pin.Length ? (byte)Pin[i] : (byte)0xFF;
          unlocked = Piv.Hex(want) == Piv.Hex(data);
          if (unlocked) { Tries = 3; return Sw(0x9000); }
          Tries--;
          return Sw(Tries == 0 ? 0x6983 : 0x63C0 | Tries);
        case 0xF7:
          if (a[3] == 0x9C) return Give(Cat(Piv.Tlv(1, new byte[] { 7 }), Piv.Tlv(2, new byte[] { 2, 3 }), Piv.Tlv(3, new byte[] { 1 }), Piv.Tlv(4, Cat(Piv.Tlv(0x81, rsa.Modulus), Piv.Tlv(0x82, rsa.Exponent)))));
          if (a[3] == 0x9A) return Give(Cat(Piv.Tlv(1, new byte[] { 0xE0 }), Piv.Tlv(2, new byte[] { 2, 3 }), Piv.Tlv(3, new byte[] { 1 }), Piv.Tlv(4, Piv.Tlv(0x86, EdPublic))));
          return Sw(0x6A88);
        case 0x87:
          if (!unlocked) return Sw(0x6982);
          if (MissTouches > 0) { MissTouches--; return Sw(0x6982); }
          if (Signed == ForgetPinAfter) { ForgetPinAfter = -1; unlocked = false; return Sw(0x6982); }
          byte[] m = null;
          foreach (var t in Piv.Tlvs(data)) if (t.Key == 0x7C) foreach (var s in Piv.Tlvs(t.Value)) if (s.Key == 0x81) m = s.Value;
          if (m == null || (a[2] == 7) != (a[3] == 0x9C) || (a[2] == 7 && m.Length != 256)) return Sw(0x6A80);
          Signed++;
          return Give(Piv.Tlv(0x7C, Piv.Tlv(0x82, a[2] == 7 ? Big(BigInteger.ModPow(Num(m), Num(rsa.D), Num(rsa.Modulus)), 256) : Ed.Sign(seed, m))));
      }
      return Sw(0x6D00);
    }

    static BigInteger Num(byte[] big) { var b = new byte[big.Length + 1]; for (int i = 0; i < big.Length; i++) b[i] = big[big.Length - 1 - i]; return new BigInteger(b); }
    static byte[] Big(BigInteger n, int size) { var l = n.ToByteArray(); var b = new byte[size]; for (int i = 0; i < size && i < l.Length; i++) b[size - 1 - i] = l[i]; return b; }
  }

  // Ed25519 (RFC 8032), written plainly: for a test, not for a real key.
  static class Ed {
    static readonly BigInteger P = BigInteger.Pow(2, 255) - 19, L = BigInteger.Pow(2, 252) + BigInteger.Parse("27742317777372353535851937790883648493");
    static readonly BigInteger D = Mod(-121665 * Inv(121666));
    static readonly BigInteger By = Mod(4 * Inv(5)), Bx = BigInteger.Parse("15112221349535400772501151409588531511454012693041857206046113283949847762202");
    static BigInteger Mod(BigInteger a) { a %= P; return a.Sign < 0 ? a + P : a; }
    static BigInteger Inv(BigInteger a) { return BigInteger.ModPow(Mod(a), P - 2, P); }
    static BigInteger[] Add(BigInteger[] a, BigInteger[] b) {
      BigInteger x = Mod((a[1] - a[0]) * (b[1] - b[0])), y = Mod((a[1] + a[0]) * (b[1] + b[0])), t = Mod(2 * D * a[3] * b[3]), z = Mod(2 * a[2] * b[2]);
      BigInteger e = y - x, f = z - t, g = z + t, h = y + x;
      return new[] { Mod(e * f), Mod(g * h), Mod(f * g), Mod(e * h) };
    }
    static byte[] Times(BigInteger n) {
      BigInteger[] r = { 0, 1, 1, 0 }, b = { Bx, By, 1, Mod(Bx * By) };
      for (; n > 0; n >>= 1) { if (!n.IsEven) r = Add(r, b); b = Add(b, b); }
      var i = Inv(r[2]);
      var o = Little(Mod(r[1] * i));
      if (!Mod(r[0] * i).IsEven) o[31] |= 0x80;
      return o;
    }
    static byte[] Little(BigInteger n) { var b = new byte[32]; var l = n.ToByteArray(); Array.Copy(l, b, Math.Min(32, l.Length)); return b; }
    static BigInteger Num(byte[] b, int at, int n) { var t = new byte[n + 1]; Array.Copy(b, at, t, 0, n); return new BigInteger(t); }
    static byte[] Hash(params byte[][] all) { var l = new List<byte>(); foreach (var a in all) l.AddRange(a); using (var h = SHA512.Create()) return h.ComputeHash(l.ToArray()); }
    static byte[] Half(byte[] seed, out BigInteger s) { var h = Hash(seed); h[0] &= 248; h[31] &= 127; h[31] |= 64; s = Num(h, 0, 32); var p = new byte[32]; Array.Copy(h, 32, p, 0, 32); return p; }
    public static byte[] Public(byte[] seed) { BigInteger s; Half(seed, out s); return Times(s); }
    public static byte[] Sign(byte[] seed, byte[] m) {
      BigInteger s; var prefix = Half(seed, out s);
      var r = Num(Hash(prefix, m), 0, 64) % L;
      var R = Times(r);
      var k = Num(Hash(R, Times(s), m), 0, 64) % L;
      var o = new byte[64];
      R.CopyTo(o, 0); Little((r + k * s) % L).CopyTo(o, 32);
      return o;
    }
  }
}
