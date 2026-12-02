import { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { SparkRenderer, SplatFileType, SplatMesh } from "@sparkjsdev/spark";

function splatTypeFromName(name: string): SplatFileType | undefined {
  const lower = name.split("?")[0].toLowerCase();
  if (lower.endsWith(".spz")) return SplatFileType.SPZ;
  if (lower.endsWith(".ply")) return SplatFileType.PLY;
  if (lower.endsWith(".splat")) return SplatFileType.SPLAT;
  if (lower.endsWith(".ksplat")) return SplatFileType.KSPLAT;
  return undefined;
}

export function SplatView({ url, filename }: { url: string; filename?: string }) {
  const host = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!url) {
      setProblem("This splat has no file address.");
      return;
    }
    setProblem(null);
    const parent = host.current;
    if (!parent) return;
    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0x12141a);
    const camera = new THREE.PerspectiveCamera(60, 1, 0.01, 1000);
    camera.position.set(0, 0, 2);
    const renderer = new THREE.WebGLRenderer({ antialias: false });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    parent.appendChild(renderer.domElement);
    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    let disposed = false;
    let splat: SplatMesh;
    try {
      const spark = new SparkRenderer({ renderer });
      scene.add(spark);
      const hint = filename || url;
      const fileType = splatTypeFromName(hint);
      splat = new SplatMesh({
        url,
        ...(fileType ? { fileType } : {}),
        ...(filename ? { fileName: filename } : {}),
      });
      void splat.initialized.catch((error: unknown) => {
        if (disposed) return;
        setProblem(
          error instanceof Error
            ? error.message
            : "This splat could not be opened. Use the rendered video if this workflow made one.",
        );
      });
    } catch (error) {
      setProblem(error instanceof Error ? error.message : "This splat could not be opened. Use the rendered video if this workflow made one.");
      renderer.dispose();
      if (renderer.domElement.parentElement === parent) parent.removeChild(renderer.domElement);
      return;
    }
    splat.quaternion.set(1, 0, 0, 0);
    scene.add(splat);
    let frame = 0;
    const resize = () => {
      const width = parent.clientWidth || 640;
      const height = 360;
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
      renderer.setSize(width, height);
    };
    resize();
    const draw = () => {
      frame = requestAnimationFrame(draw);
      controls.update();
      renderer.render(scene, camera);
    };
    draw();
    window.addEventListener("resize", resize);
    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", resize);
      controls.dispose();
      scene.remove(splat);
      splat.dispose();
      renderer.dispose();
      if (renderer.domElement.parentElement === parent) parent.removeChild(renderer.domElement);
    };
  }, [url, filename]);

  return (
    <div>
      {problem ? <p className="hint">{problem}</p> : null}
      <div ref={host} className="mesh-view" />
    </div>
  );
}
