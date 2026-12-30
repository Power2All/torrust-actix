const path = require('path');
const webpack = require('webpack');

module.exports = [
  {
    name: 'browser',
    entry: './src/rtctorrent.js',
    output: {
      filename: 'rtctorrent.browser.js',
      path: path.resolve(__dirname, 'dist'),
      library: {
        name: 'RtcTorrent',
        type: 'umd',
        export: 'default'
      },
      globalObject: 'this'
    },
    target: 'web',
    resolve: {
      extensions: ['.js'],
      // fs and path are only required behind an isBrowser guard, so the
      // browser bundle never reaches them. Stubbing them out instead of
      // polyfilling keeps node-stdlib-browser out of the shipped bundle.
      // Only the Buffer global is real.
      fallback: {
        "fs": false,
        "path": false,
        // Node.js WebRTC packages: the browser has a native RTCPeerConnection.
        "wrtc": false,
        "@roamhq/wrtc": false,
        "node-webrtc": false,
        "buffer": require.resolve("buffer/")
      }
    },
    plugins: [
      new webpack.ProvidePlugin({ Buffer: ['buffer', 'Buffer'] })
    ],
    mode: 'production',
    devtool: false
  },
  {
    name: 'node',
    entry: './src/rtctorrent.js',
    output: {
      filename: 'rtctorrent.node.js',
      path: path.resolve(__dirname, 'dist'),
      library: {
        name: 'RtcTorrent',
        type: 'umd',
        export: 'default'
      },
      globalObject: 'this'
    },
    target: 'node',
    externals: {
      'wrtc': 'commonjs wrtc',
      '@roamhq/wrtc': 'commonjs @roamhq/wrtc',
      'node-webrtc': 'commonjs node-webrtc'
    },
    mode: 'production',
    devtool: false
  }
];