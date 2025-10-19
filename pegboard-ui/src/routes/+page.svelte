<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  let output = $state("");
  let isProcessing = $state(false);

  async function handleSortClips() {
    try {
      isProcessing = true;
      output = "Sorting clips...";
      const result = await invoke<string>("sort_clips", { directory: "." });
      output = result;
    } catch (error) {
      output = `Error: ${error}`;
    } finally {
      isProcessing = false;
    }
  }

  async function handleSortSongs() {
    try {
      isProcessing = true;
      output = "Sorting songs...";
      const result = await invoke<string>("sort_songs", { directory: "." });
      output = result;
    } catch (error) {
      output = `Error: ${error}`;
    } finally {
      isProcessing = false;
    }
  }

  async function handleConvertFlac() {
    try {
      isProcessing = true;
      output = "Converting FLAC files...";
      const result = await invoke<string>("convert_flac", {
        directory: ".",
        deleteOriginals: false,
      });
      output = result;
    } catch (error) {
      output = `Error: ${error}`;
    } finally {
      isProcessing = false;
    }
  }

  async function handleExtractArchives() {
    try {
      isProcessing = true;
      output = "Extracting archives...";
      const result = await invoke<string>("extract_archives", {
        directory: ".",
        overwrite: false,
        deleteAfter: false,
      });
      output = result;
    } catch (error) {
      output = `Error: ${error}`;
    } finally {
      isProcessing = false;
    }
  }

  async function handleSortFilms() {
    try {
      isProcessing = true;
      output = "Sorting films...";
      const result = await invoke<string>("sort_films", { directory: "." });
      output = result;
    } catch (error) {
      output = `Error: ${error}`;
    } finally {
      isProcessing = false;
    }
  }
</script>

<main class="container">
  <h1>🎯 Pegboard</h1>
  <p class="subtitle">Media Organization Tools</p>

  <div class="tools-grid">
    <div class="tool-card">
      <div class="tool-icon">🎬</div>
      <h3>Sort Clips</h3>
      <p>Organize video clips by date, resolution, and duration</p>
      <button onclick={handleSortClips} disabled={isProcessing}> Sort Clips </button>
    </div>

    <div class="tool-card">
      <div class="tool-icon">🎵</div>
      <h3>Sort Songs</h3>
      <p>Organize music files by artist and album</p>
      <button onclick={handleSortSongs} disabled={isProcessing}> Sort Songs </button>
    </div>

    <div class="tool-card">
      <div class="tool-icon">🎧</div>
      <h3>Convert FLAC</h3>
      <p>Convert FLAC/WAV files to MP3 format</p>
      <button onclick={handleConvertFlac} disabled={isProcessing}> Convert Files </button>
    </div>

    <div class="tool-card">
      <div class="tool-icon">📦</div>
      <h3>Extract Archives</h3>
      <p>Extract RAR, ZIP, and 7Z archives</p>
      <button onclick={handleExtractArchives} disabled={isProcessing}> Extract Archives </button>
    </div>

    <div class="tool-card">
      <div class="tool-icon">🎞️</div>
      <h3>Sort Films</h3>
      <p>Organize film files (Work in Progress)</p>
      <button onclick={handleSortFilms} disabled={isProcessing}> Sort Films </button>
    </div>
  </div>

  {#if output}
    <div class="output-section">
      <h3>Output</h3>
      <pre>{output}</pre>
    </div>
  {/if}
</main>

<style>
  :global(body) {
    margin: 0;
    padding: 0;
  }

  :root {
    font-family:
      "Inter",
      -apple-system,
      BlinkMacSystemFont,
      "Segoe UI",
      Roboto,
      Oxygen,
      Ubuntu,
      Cantarell,
      sans-serif;
    font-size: 16px;
    line-height: 24px;
    font-weight: 400;

    color: #0f0f0f;
    background-color: #f6f6f6;

    font-synthesis: none;
    text-rendering: optimizeLegibility;
    -webkit-font-smoothing: antialiased;
    -moz-osx-font-smoothing: grayscale;
  }

  .container {
    max-width: 1200px;
    margin: 0 auto;
    padding: 2rem;
  }

  h1 {
    text-align: center;
    font-size: 3rem;
    margin-bottom: 0.5rem;
    background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
    -webkit-background-clip: text;
    -webkit-text-fill-color: transparent;
    background-clip: text;
  }

  .subtitle {
    text-align: center;
    color: #666;
    margin-bottom: 3rem;
    font-size: 1.2rem;
  }

  .tools-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 1.5rem;
    margin-bottom: 2rem;
  }

  .tool-card {
    background: white;
    border-radius: 12px;
    padding: 2rem;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.1);
    transition:
      transform 0.2s,
      box-shadow 0.2s;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
  }

  .tool-card:hover {
    transform: translateY(-4px);
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.15);
  }

  .tool-icon {
    font-size: 3rem;
    margin-bottom: 1rem;
  }

  .tool-card h3 {
    margin: 0 0 0.5rem 0;
    color: #333;
  }

  .tool-card p {
    color: #666;
    font-size: 0.9rem;
    margin-bottom: 1.5rem;
    flex-grow: 1;
  }

  button {
    border-radius: 8px;
    border: none;
    padding: 0.75em 1.5em;
    font-size: 1em;
    font-weight: 600;
    font-family: inherit;
    color: white;
    background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
    cursor: pointer;
    transition:
      opacity 0.2s,
      transform 0.1s;
    width: 100%;
  }

  button:hover:not(:disabled) {
    opacity: 0.9;
    transform: scale(1.02);
  }

  button:active:not(:disabled) {
    transform: scale(0.98);
  }

  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .output-section {
    background: white;
    border-radius: 12px;
    padding: 1.5rem;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.1);
    margin-top: 2rem;
  }

  .output-section h3 {
    margin-top: 0;
    color: #333;
  }

  .output-section pre {
    background: #f5f5f5;
    padding: 1rem;
    border-radius: 8px;
    overflow-x: auto;
    color: #333;
    font-size: 0.9rem;
    line-height: 1.5;
    margin: 0;
  }

  @media (prefers-color-scheme: dark) {
    :root {
      color: #f6f6f6;
      background-color: #1a1a1a;
    }

    .subtitle {
      color: #aaa;
    }

    .tool-card {
      background: #2a2a2a;
      box-shadow: 0 2px 8px rgba(0, 0, 0, 0.3);
    }

    .tool-card:hover {
      box-shadow: 0 4px 16px rgba(0, 0, 0, 0.4);
    }

    .tool-card h3 {
      color: #f6f6f6;
    }

    .tool-card p {
      color: #aaa;
    }

    .output-section {
      background: #2a2a2a;
      box-shadow: 0 2px 8px rgba(0, 0, 0, 0.3);
    }

    .output-section h3 {
      color: #f6f6f6;
    }

    .output-section pre {
      background: #1a1a1a;
      color: #f6f6f6;
    }
  }
</style>
