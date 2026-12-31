# Puts the icon and the sound bank into a built Taktonia.exe. Called by build.ps1.
param([string]$Exe, [string]$Bank, [string]$Temp)
$ErrorActionPreference = 'Stop'
$rgba = Join-Path $Temp 'icon.rgba'
$p = Start-Process $Exe -ArgumentList '--icon', "`"$rgba`"" -PassThru
$null = $p.Handle
$p.WaitForExit()
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System; using System.IO; using System.Drawing; using System.Drawing.Imaging; using System.Drawing.Drawing2D; using System.Runtime.InteropServices;
public static class Pack {
  [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr BeginUpdateResource(string f,bool del);
  [DllImport("kernel32",SetLastError=true)] static extern bool UpdateResource(IntPtr h,IntPtr type,IntPtr name,ushort lang,byte[] d,int n);
  [DllImport("kernel32",SetLastError=true)] static extern bool EndUpdateResource(IntPtr h,bool discard);
  public static string Icon(string exe,string rgba){
    var b=File.ReadAllBytes(rgba); int w=(int)Math.Round(Math.Sqrt(b.Length/4)); if(w*w*4!=b.Length) return "not a square icon: "+b.Length;
    for(int i=0;i<b.Length;i+=4){ byte t=b[i]; b[i]=b[i+2]; b[i+2]=t; }
    var src=new Bitmap(w,w,PixelFormat.Format32bppArgb); var d=src.LockBits(new Rectangle(0,0,w,w),ImageLockMode.WriteOnly,PixelFormat.Format32bppArgb); Marshal.Copy(b,0,d.Scan0,b.Length); src.UnlockBits(d);
    int[] sizes={256,64,48,32,24,16}; var g=new MemoryStream(); var bw=new BinaryWriter(g); bw.Write((short)0); bw.Write((short)1); bw.Write((short)sizes.Length);
    var h=BeginUpdateResource(exe,false); if(h==IntPtr.Zero) return "BeginUpdateResource "+Marshal.GetLastWin32Error();
    for(int k=0;k<sizes.Length;k++){ int z=sizes[k]; var bm=new Bitmap(z,z,PixelFormat.Format32bppArgb); using(var gr=Graphics.FromImage(bm)){ gr.InterpolationMode=InterpolationMode.HighQualityBicubic; gr.PixelOffsetMode=PixelOffsetMode.HighQuality; gr.DrawImage(src,0,0,z,z); }
      var m=new MemoryStream(); bm.Save(m,ImageFormat.Png); var png=m.ToArray();
      if(!UpdateResource(h,(IntPtr)3,(IntPtr)(k+1),1033,png,png.Length)) return "UpdateResource "+Marshal.GetLastWin32Error();
      bw.Write((byte)(z==256?0:z)); bw.Write((byte)(z==256?0:z)); bw.Write((short)0); bw.Write((short)1); bw.Write((short)32); bw.Write(png.Length); bw.Write((short)(k+1)); }
    var grp=g.ToArray(); if(!UpdateResource(h,(IntPtr)14,(IntPtr)1,1033,grp,grp.Length)) return "icon group "+Marshal.GetLastWin32Error();
    return EndUpdateResource(h,false) ? "icon added" : "EndUpdateResource "+Marshal.GetLastWin32Error(); }
  public static long Join(string exe,string bank){ using(var o=new FileStream(exe,FileMode.Append)) using(var i=File.OpenRead(bank)){ i.CopyTo(o,1<<20); return o.Length; } }
}
'@

# An antivirus may hold a new exe for a few seconds, so each step is tried again.
function Invoke-Patiently([scriptblock]$step) {
    for ($i = 1; ; $i++) {
        try { return & $step } catch { if ($i -ge 40) { throw }; Start-Sleep -Milliseconds 500 }
    }
}

Invoke-Patiently { $r = [Pack]::Icon($Exe, $rgba); if ($r -ne 'icon added') { throw "Could not add the icon: $r" } }
Remove-Item $rgba
if (Test-Path $Bank) {
    $size = Invoke-Patiently { [Pack]::Join($Exe, $Bank) }
    "{0:N0} MB with sounds: {1}" -f ($size / 1MB), $Exe
} else {
    Write-Warning "No sound bank at $Bank. The program works, but real instruments are silent. Download taktonia.bank from Releases into the bank folder and build again."
}
