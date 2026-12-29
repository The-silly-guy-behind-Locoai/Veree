class Veri < Formula
  desc "Systems language with built-in contracts and proofs"
  # OWNER is the account that holds the repository; replace it here and in
  # `head` (and in `url`, once there is a release).
  homepage "https://github.com/OWNER/Veri"
  # The first release adds two lines here, with real values:
  #   url "https://github.com/OWNER/Veri/archive/refs/tags/vVERSION.tar.gz"
  #   sha256 "..."
  # docs/RELEASING.md in the main repository says how to get them.
  license any_of: ["MIT", "Apache-2.0"]
  head "https://github.com/OWNER/Veri.git", branch: "main"

  depends_on "rust" => :build
  depends_on "z3"

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/veri-cli")
  end

  test do
    (testpath/"half.vr").write <<~VERI
      fn half(x: i64) -> i64:
          requires x >= 0
          ensures 0 <= result <= x
          x / 2

      fn main(): print("half of 42 is {half(42)}")
    VERI
    assert_equal "half of 42 is 21\n", shell_output("#{bin}/veri run half.vr")

    # Every check is proved, by the Z3 of the `z3` formula.
    ENV["VERI_Z3"] = (Formula["z3"].opt_bin/"z3").to_s
    system bin/"veri", "prove", "half.vr"

    # Without its `requires` line the contract does not hold.
    inreplace "half.vr", "    requires x >= 0\n", ""
    assert_match "V0300", shell_output("#{bin}/veri prove half.vr 2>&1", 1)

    system bin/"veri", "build", "--target", "c", "half.vr"
    assert_equal "half of 42 is 21\n", shell_output("./half")
  end
end
