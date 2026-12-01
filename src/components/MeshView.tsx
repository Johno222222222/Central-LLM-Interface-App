import { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

export function MeshView({ url }: { url: string }) {
  const host = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0x12141a);
    const camera = new THREE.PerspectiveCamera(45, 1, 0.01, 100);
    camera.position.set(1.4, 1.1, 1.8);
    const renderer = new THREE.WebGLRenderer({ antialias: true });
    renderer.setPixelRatio(window.devicePixelRatio);
    parent.appendChild(renderer.domElement);
    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    scene.add(new THREE.AmbientLight(0xffffff, 0.7));
    const key = new THREE.DirectionalLight(0xffffff, 1.4);
    key.position.set(2, 3, 2);
    scene.add(key);
    const grid = new THREE.GridHelper(4, 8, 0x3a4150, 0x2a303a);
    scene.add(grid);
    let frame = 0;
    const resize = () => {
      const width = parent.clientWidth || 640;
      const height = 360;
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
      renderer.setSize(width, height);
    };
    resize();
    const loader = new GLTFLoader();
    loader.load(
      url,
      (gltf) => {
        const box = new THREE.Box3().setFromObject(gltf.scene);
        const size = box.getSize(new THREE.Vector3()).length() || 1;
        gltf.scene.position.sub(box.getCenter(new THREE.Vector3()));
        gltf.scene.scale.setScalar(1.4 / size);
        scene.add(gltf.scene);
      },
      undefined,
      () => {
        setProblem("Could not load this GLB. Use Reveal in folder if the file is there.");
      },
    );
    const draw = () => {
      frame = requestAnimationFrame(draw);
      controls.update();
      renderer.render(scene, camera);
    };
    draw();
    window.addEventListener("resize", resize);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", resize);
      controls.dispose();
      renderer.dispose();
      parent.removeChild(renderer.domElement);
    };
  }, [url]);

  return (
    <div>
      {problem ? <p className="hint">{problem}</p> : null}
      <div ref={host} className="mesh-view" />
    </div>
  );
}
