package com.microsoft.prompty;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assumptions.assumeTrue;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

/** File-reference containment must fully resolve multi-hop symlinks (spec §2.5). */
class FileReferenceSymlinkTest {

  @TempDir Path tmp;

  private static boolean tryLink(Path link, Path target) {
    try {
      Files.createSymbolicLink(link, target);
      return true;
    } catch (IOException | UnsupportedOperationException | SecurityException e) {
      return false;
    }
  }

  /** Creates tmp/external/secret.txt, tmp/prompts, and a relative prompts/sub -> .. link. */
  private Path twoHopFixture() throws IOException {
    Files.createDirectories(tmp.resolve("external"));
    Files.writeString(tmp.resolve("external").resolve("secret.txt"), "secret", StandardCharsets.UTF_8);
    Path promptDir = Files.createDirectories(tmp.resolve("prompts"));
    assumeTrue(tryLink(promptDir.resolve("sub"), Path.of("..")), "symlinks are not available");
    return promptDir;
  }

  private static Path writePrompt(Path dir, String ref) throws IOException {
    Path p = dir.resolve("t.prompty");
    Files.writeString(
        p, "---\nname: t\ndescription: \"${file:" + ref + "}\"\n---\nHello\n", StandardCharsets.UTF_8);
    return p;
  }

  @Test
  void twoHopDirectorySymlinkEscapeRejected() throws IOException {
    Path promptDir = twoHopFixture();
    Files.createSymbolicLink(promptDir.resolve("assets"), Path.of("sub", "external"));
    Path p = writePrompt(promptDir, "assets/secret.txt");
    LoadException e = assertThrows(LoadException.class, () -> Loader.load(p));
    assertEquals(LoadException.Kind.FILE_REFERENCE, e.kind());
  }

  @Test
  void twoHopLeafSymlinkEscapeRejected() throws IOException {
    Path promptDir = twoHopFixture();
    Files.createSymbolicLink(promptDir.resolve("notes.txt"), Path.of("sub", "external", "secret.txt"));
    Path p = writePrompt(promptDir, "notes.txt");
    LoadException e = assertThrows(LoadException.class, () -> Loader.load(p));
    assertEquals(LoadException.Kind.FILE_REFERENCE, e.kind());
  }

  @Test
  void inBundleSymlinkLoads() throws IOException {
    Path promptDir = Files.createDirectories(tmp.resolve("prompts").resolve("real")).getParent();
    Files.writeString(promptDir.resolve("real").resolve("info.txt"), "in bundle", StandardCharsets.UTF_8);
    assumeTrue(tryLink(promptDir.resolve("docs"), Path.of("real")), "symlinks are not available");
    Path p = writePrompt(promptDir, "docs/info.txt");
    assertEquals("in bundle", Loader.load(p).description);
  }
}
